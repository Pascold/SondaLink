//! Files on a server over SFTP.

use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::join_all;
use russh::client::Handle;
use russh::ChannelMsg;
use russh_sftp::client::error::Error;
use russh_sftp::client::rawsession::SftpResult;
use russh_sftp::client::{Config, RawSftpSession};
use russh_sftp::protocol::{File, FileAttributes, Name, OpenFlags, StatusCode};
use sondalink_core::connect::{ConnectError, ErrorKind};
use sondalink_core::files::name::{escape, is_plain, unescape};
use sondalink_core::files::{Capabilities, Entry, FileError, FileErrorKind, Kind, Meta, RemoteFs};
use tokio::sync::OnceCell;

use crate::connection::{ssh_error, Client, Ending};

/// How long the server may take to start SFTP.
const LIMIT: Duration = Duration::from_secs(30);
/// How long it may take for each answer.
const ANSWER_LIMIT: u64 = 30;

/// Pieces of a folder asked for at the same time, once it turns out to
/// have many. A server gives about a hundred names in each, so on a slow
/// line a large folder would take forever one by one.
const PIECES_AT_ONCE: usize = 16;

/// The files of a server.
pub(crate) struct Sftp {
    session: RawSftpSession,
    ending: Ending,
    home: OnceCell<String>,
}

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
    session.init().await.map_err(no_files)?;
    Ok(Sftp {
        session,
        ending,
        home: OnceCell::new(),
    })
}

fn file_error(error: Error) -> FileError {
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

fn meta(attributes: &FileAttributes, line: &str) -> Meta {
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

impl Sftp {
    /// Reads an open folder to its end.
    async fn entries(&self, handle: &russh_sftp::protocol::SftpHandle) -> SftpResult<Vec<Entry>> {
        let mut entries = Vec::new();
        let mut pieces = 1;
        loop {
            let mut end = false;
            for piece in join_all((0..pieces).map(|_| self.session.readdir(handle.clone()))).await {
                match piece {
                    Ok(piece) => entries.extend(piece.files.iter().filter_map(entry)),
                    Err(Error::Status(s)) if s.status_code == StatusCode::Eof => end = true,
                    Err(error) => return Err(error),
                }
            }
            if end {
                return Ok(entries);
            }
            pieces = (pieces * 2).min(PIECES_AT_ONCE);
        }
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
        let entries = self.entries(&handle).await;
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
