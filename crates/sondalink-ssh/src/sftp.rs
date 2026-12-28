//! Files on a server over SFTP.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::join_all;
use russh::client::Handle;
use russh::ChannelMsg;
use russh_sftp::client::error::Error;
use russh_sftp::client::rawsession::{Limits, SftpResult};
use russh_sftp::client::{Config, RawSftpSession};
use russh_sftp::extensions::LIMITS;
use russh_sftp::protocol::{File, FileAttributes, Name, OpenFlags, StatusCode};
use sondalink_core::connect::{ConnectError, ErrorKind};
use sondalink_core::files::name::{escape, is_plain, unescape};
use sondalink_core::files::{
    Capabilities, Entry, FileError, FileErrorKind, FileReader, FileWriter, Kind, Meta, RemoteFs,
    Start,
};
use tokio::sync::OnceCell;

use crate::connection::{ssh_error, Client, Ending};
use crate::flow::{Reader, Writer};

/// How long the server may take to start SFTP.
const LIMIT: Duration = Duration::from_secs(30);
/// How long it may take for each answer.
const ANSWER_LIMIT: u64 = 60;

/// Pieces of a folder asked for at the same time, once it turns out to
/// have many. A server gives about a hundred names in each, so on a slow
/// line a large folder would take forever one by one.
const PIECES_AT_ONCE: usize = 16;

/// The files of a server.
pub(crate) struct Sftp {
    session: Arc<RawSftpSession>,
    ending: Ending,
    home: OnceCell<String>,
    /// The server tells its limits.
    has_limits: bool,
    /// The largest pieces it reads and writes.
    pieces: OnceCell<Pieces>,
}

#[derive(Debug, Clone, Copy)]
struct Pieces {
    read: u32,
    write: u32,
}

/// Every server takes pieces of this size.
const SAFE_PIECE: u32 = 32 * 1024;
/// The most asked of one that takes more. A packet must stay below the
/// 256 KiB both sides allow.
const LARGEST_READ: u32 = 128 * 1024;
const LARGEST_WRITE: u32 = 128 * 1024;

/// The most names taken from one folder. A server that never comes to an end
/// must not fill the memory.
const MOST_ENTRIES: usize = 4_000_000;

fn no_files(detail: impl ToString) -> ConnectError {
    ConnectError::new(ErrorKind::NoFiles, detail)
}

/// Starts SFTP in a channel of its own.
pub(crate) async fn open(handle: &Handle<Client>, ending: Ending) -> Result<Sftp, ConnectError> {
    tokio::time::timeout(LIMIT, start(handle, ending))
        .await
        .unwrap_or_else(|error| Err(ConnectError::new(ErrorKind::TimedOut, error)))
}

async fn start(handle: &Handle<Client>, ending: Ending) -> Result<Sftp, ConnectError> {
    let mut channel = handle.channel_open_session().await.map_err(|e| match e {
        russh::Error::ChannelOpenFailure(_) => no_files(e),
        e => ssh_error(&e),
    })?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| ssh_error(&e))?;
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => break,
            Some(ChannelMsg::Failure | ChannelMsg::Close) => {
                return Err(no_files("the server has no SFTP"))
            }
            Some(_) => {}
            None => {
                let lost = ending.borrow().clone();
                return Err(lost.unwrap_or_else(|| no_files("the server has no SFTP")));
            }
        }
    }
    let config = Config {
        request_timeout_secs: ANSWER_LIMIT,
        ..Config::default()
    };
    let session = RawSftpSession::new_with_config(channel.into_stream(), config);
    let version = session.init().await.map_err(no_files)?;
    Ok(Sftp {
        has_limits: version.extensions.contains_key(LIMITS),
        pieces: OnceCell::new(),
        session: Arc::new(session),
        ending,
        home: OnceCell::new(),
    })
}

pub(crate) fn file_error(error: Error) -> FileError {
    let kind = match &error {
        Error::Status(status) => match status.status_code {
            StatusCode::NoSuchFile => FileErrorKind::NotFound,
            StatusCode::PermissionDenied => FileErrorKind::Denied,
            StatusCode::OpUnsupported => FileErrorKind::Unsupported,
            StatusCode::NoConnection | StatusCode::ConnectionLost => FileErrorKind::Closed,
            _ => FileErrorKind::Other,
        },
        Error::Timeout => FileErrorKind::TimedOut,
        // The library says so in words only when its channel is gone.
        Error::IO(_) | Error::UnexpectedBehavior(_) => FileErrorKind::Closed,
        Error::Limited(_) | Error::UnexpectedPacket => FileErrorKind::Other,
    };
    FileError::new(kind, error)
}

pub(crate) fn meta(attributes: &FileAttributes, line: &str) -> Meta {
    const KIND: u32 = 0o170_000;
    let mode = attributes.permissions;
    let kind = match mode.map(|mode| mode & KIND) {
        Some(0o040_000) => Kind::Folder,
        Some(0o120_000) => Kind::Link,
        Some(0o100_000) => Kind::File,
        // Some servers tell the kind only in the line for people.
        None | Some(0) => match line.chars().next() {
            Some('d') => Kind::Folder,
            Some('l') => Kind::Link,
            _ => Kind::File,
        },
        Some(_) => Kind::Other,
    };
    Meta {
        kind,
        size: attributes.size.filter(|_| kind == Kind::File),
        modified: attributes.mtime.map(i64::from),
        mode: mode.map(|mode| mode & 0o7777),
    }
}

/// The only name in an answer about one path.
fn only_name(names: Name) -> Result<String, FileError> {
    match names.files.first() {
        Some(file) => Ok(escape(file.filename.as_bytes())),
        None => Err(FileError::new(FileErrorKind::Other, "an empty answer")),
    }
}

fn entry(file: &File) -> Option<Entry> {
    let name = escape(file.filename.as_bytes());
    if matches!(&*name, "." | "..") {
        return None;
    }
    if !is_plain(&name) {
        // It would lead out of the folder.
        tracing::warn!("the server gave the name {name:?}, which is left out");
        return None;
    }
    let meta = meta(&file.attrs, &file.longname);
    Some(Entry::new(name, meta))
}

/// Reads an open folder to its end, about `most` names at most. `read` asks
/// for its next piece.
async fn entries<F, A>(most: usize, read: F) -> SftpResult<Vec<Entry>>
where
    F: Fn() -> A,
    A: Future<Output = SftpResult<Name>>,
{
    let mut entries = Vec::new();
    let mut pieces = 1;
    loop {
        let mut end = false;
        for piece in join_all((0..pieces).map(|_| read())).await {
            match piece {
                Ok(piece) => entries.extend(piece.files.iter().filter_map(entry)),
                Err(Error::Status(s)) if s.status_code == StatusCode::Eof => end = true,
                Err(error) => return Err(error),
            }
        }
        if end {
            return Ok(entries);
        }
        if entries.len() > most {
            return Err(Error::Limited("the list has no end".into()));
        }
        pieces = (pieces * 2).min(PIECES_AT_ONCE);
    }
}

impl Sftp {
    async fn pieces(&self) -> Pieces {
        let ask = || async {
            let mut pieces = Pieces {
                read: SAFE_PIECE,
                write: SAFE_PIECE,
            };
            if !self.has_limits {
                return pieces;
            }
            match self.session.limits().await.map(Limits::from) {
                Ok(limits) => {
                    let sane = |told: Option<u64>, most: u32| {
                        let told = told.and_then(|told| u32::try_from(told).ok());
                        told.map_or(SAFE_PIECE, |told| told.clamp(1024, most))
                    };
                    pieces.read = sane(limits.read_len, LARGEST_READ);
                    pieces.write = sane(limits.write_len, LARGEST_WRITE);
                }
                Err(error) => tracing::debug!("no limits: {error}"),
            }
            pieces
        };
        *self.pieces.get_or_init(ask).await
    }

    async fn is_folder(&self, path: &str) -> Option<bool> {
        let meta = self.stat_target(path).await.ok()?;
        Some(meta.kind == Kind::Folder)
    }
}

#[async_trait]
impl RemoteFs for Sftp {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            chmod: true,
            symlink: true,
            trash: false,
        }
    }

    fn is_shared(&self) -> bool {
        true
    }

    async fn read(
        &self,
        path: &str,
        from: u64,
        size: Option<u64>,
    ) -> Result<Box<dyn FileReader>, FileError> {
        let piece = self.pieces().await.read;
        let empty = FileAttributes::empty();
        let opened = self.session.open(unescape(path), OpenFlags::READ, empty);
        let handle = opened.await.map_err(file_error)?.handle;
        let session = self.session.clone();
        Ok(Box::new(Reader::new(session, handle, from, size, piece)))
    }

    async fn write(&self, path: &str, start: Start) -> Result<Box<dyn FileWriter>, FileError> {
        let piece = self.pieces().await.write;
        let (flags, from) = match start {
            Start::New => (OpenFlags::CREATE | OpenFlags::EXCLUDE, 0),
            Start::Over => (OpenFlags::CREATE | OpenFlags::TRUNCATE, 0),
            Start::At(from) => (OpenFlags::empty(), from),
        };
        let flags = flags | OpenFlags::WRITE;
        let empty = FileAttributes::empty();
        let opened = self.session.open(unescape(path), flags, empty);
        let handle = opened.await.map_err(file_error)?.handle;
        let session = self.session.clone();
        Ok(Box::new(Writer::new(session, handle, from, piece as usize)))
    }

    async fn home(&self) -> Result<String, FileError> {
        let home = self.home.get_or_try_init(|| async {
            let names = self.session.realpath(".").await.map_err(file_error)?;
            only_name(names)
        });
        home.await.cloned()
    }

    async fn list(&self, folder: &str) -> Result<Vec<Entry>, FileError> {
        let handle = match self.session.opendir(unescape(folder)).await {
            Ok(handle) => handle.handle,
            Err(error) => {
                let error = file_error(error);
                // Servers have no word for this mistake.
                let unclear = matches!(error.kind, FileErrorKind::NotFound | FileErrorKind::Other);
                return Err(
                    match unclear && self.is_folder(folder).await == Some(false) {
                        true => FileError::new(FileErrorKind::NotAFolder, error.detail),
                        false => error,
                    },
                );
            }
        };
        let entries = entries(MOST_ENTRIES, || self.session.readdir(handle.clone())).await;
        if let Err(error) = self.session.close(handle).await {
            tracing::debug!("a folder was not closed: {error}");
        }
        entries.map_err(file_error)
    }

    async fn stat(&self, path: &str) -> Result<Meta, FileError> {
        let answer = self.session.lstat(unescape(path)).await;
        answer.map(|a| meta(&a.attrs, "")).map_err(file_error)
    }

    async fn stat_target(&self, path: &str) -> Result<Meta, FileError> {
        let answer = self.session.stat(unescape(path)).await;
        answer.map(|a| meta(&a.attrs, "")).map_err(file_error)
    }

    async fn read_link(&self, path: &str) -> Result<String, FileError> {
        let names = self.session.readlink(unescape(path)).await;
        only_name(names.map_err(file_error)?)
    }

    async fn create_folder(&self, path: &str) -> Result<(), FileError> {
        let made = self
            .session
            .mkdir(unescape(path), FileAttributes::empty())
            .await;
        made.map(drop).map_err(file_error)
    }

    async fn create_file(&self, path: &str) -> Result<(), FileError> {
        let flags = OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE;
        let file = self
            .session
            .open(unescape(path), flags, FileAttributes::empty())
            .await
            .map_err(file_error)?;
        self.session
            .close(file.handle)
            .await
            .map(drop)
            .map_err(file_error)
    }

    async fn create_link(&self, path: &str, target: &str) -> Result<(), FileError> {
        // OpenSSH took the two the wrong way round, against the text of
        // the protocol, and the other servers followed it.
        let (first, second) = (unescape(target), unescape(path));
        let made = self.session.symlink(first, second).await;
        made.map(drop).map_err(file_error)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), FileError> {
        let renamed = self.session.rename(unescape(from), unescape(to)).await;
        renamed.map(drop).map_err(file_error)
    }

    async fn remove_file(&self, path: &str) -> Result<(), FileError> {
        let removed = self.session.remove(unescape(path)).await;
        removed.map(drop).map_err(file_error)
    }

    async fn remove_folder(&self, path: &str) -> Result<(), FileError> {
        let Err(error) = self.session.rmdir(unescape(path)).await else {
            return Ok(());
        };
        let error = file_error(error);
        if error.kind == FileErrorKind::Other
            && self.list(path).await.is_ok_and(|left| !left.is_empty())
        {
            return Err(FileError::new(FileErrorKind::NotEmpty, error.detail));
        }
        Err(error)
    }

    async fn set_mode(&self, path: &str, mode: u32) -> Result<(), FileError> {
        let attributes = FileAttributes {
            permissions: Some(mode & 0o7777),
            ..FileAttributes::empty()
        };
        let changed = self.session.setstat(unescape(path), attributes).await;
        changed.map(drop).map_err(file_error)
    }

    async fn closed(&self) -> ConnectError {
        let mut ending = self.ending.subscribe();
        let ended = ending.wait_for(Option::is_some).await;
        let error = ended.ok().and_then(|error| error.clone());
        error.unwrap_or_else(|| ConnectError::new(ErrorKind::Closed, ""))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use russh_sftp::protocol::Status;

    use super::*;

    /// Reads a folder that gives ten names at a time, `pieces` times. Tells
    /// also how often it was asked.
    async fn read(most: usize, pieces: usize) -> (SftpResult<Vec<Entry>>, usize) {
        let asked = Cell::new(0);
        let result = entries(most, || {
            let piece = asked.replace(asked.get() + 1);
            async move {
                if piece >= pieces {
                    return Err(Error::Status(Status {
                        id: 0,
                        status_code: StatusCode::Eof,
                        error_message: String::new(),
                        language_tag: String::new(),
                    }));
                }
                let file = |n| File::new(format!("{piece}-{n}"), FileAttributes::empty());
                let files = (0..10).map(file).collect();
                Ok(Name { id: 0, files })
            }
        })
        .await;
        (result, asked.get())
    }

    #[tokio::test]
    async fn a_folder_without_an_end_is_given_up() {
        let (whole, _) = read(1000, 50).await;
        assert_eq!(whole.unwrap().len(), 500);

        let (endless, asked) = read(1000, usize::MAX).await;
        assert!(matches!(endless, Err(Error::Limited(_))), "{endless:?}");
        // It stops right after the limit.
        assert!(asked <= 100 + PIECES_AT_ONCE, "{asked}");
    }
}
