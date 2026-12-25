//! Files on a server and on this computer: what a protocol gives, and what
//! the panels do with it. The disk of this computer is one more
//! [`RemoteFs`], so both panels work the same way.

pub mod local;
pub mod name;
pub mod tree;

use async_trait::async_trait;
use futures_util::{stream, StreamExt as _};
use serde::{Deserialize, Serialize};

use crate::connect::{clean, ConnectError};

/// Links of one folder that are looked behind, and how many at once.
const MOST_LINKS: usize = 2000;
const LINKS_AT_ONCE: usize = 32;
/// The same where one question waits for another.
const MOST_LINKS_SLOWLY: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    File,
    Folder,
    /// A symbolic link, never followed unless the user opens it.
    Link,
    /// A device, a pipe or something else that is no file.
    Other,
}

/// What is known about a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Meta {
    pub kind: Kind,
    pub size: Option<u64>,
    /// Seconds since 1970.
    pub modified: Option<i64>,
    /// Permissions as chmod takes them, without the kind of the file.
    pub mode: Option<u32>,
}

/// Something in a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// See [`name`].
    pub name: String,
    #[serde(flatten)]
    pub meta: Meta,
    pub hidden: bool,
    /// A link that leads to a folder.
    pub to_folder: bool,
}

impl Entry {
    /// An entry with the usual rule for hidden files.
    pub fn new(name: String, meta: Meta) -> Self {
        Self {
            hidden: name.starts_with('.'),
            name,
            meta,
            to_folder: false,
        }
    }
}

/// What the files of a place can do besides the usual. The window hides
/// the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    pub chmod: bool,
    pub symlink: bool,
    /// Deleted files go to the trash.
    pub trash: bool,
}

/// One step of a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Crumb {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileErrorKind {
    NotFound,
    Denied,
    /// There is something with this name already.
    Exists,
    NotAFolder,
    NotEmpty,
    /// The name cannot be used.
    Name,
    NoSpace,
    Unsupported,
    TimedOut,
    /// The system did not take it into the trash.
    NotTrashed,
    /// The file ended up shorter or longer than it should be.
    Incomplete,
    /// The file changed while it was copied.
    Changed,
    /// The file that should be continued is not the beginning of the other.
    NotTheSame,
    /// A link to a folder, which transfers do not follow.
    FolderLink,
    /// Neither a file nor a folder.
    Special,
    /// The server gave no better reason.
    Refused,
    /// The connection for the content of files does not come about.
    NoData,
    /// The connection is gone.
    Closed,
    Other,
}

impl FileErrorKind {
    /// The text that says what happened and what to do.
    pub fn text_key(self) -> &'static str {
        match self {
            Self::NotFound => "files.error_not_found",
            Self::Denied => "files.error_denied",
            Self::Exists => "files.error_exists",
            Self::NotAFolder => "files.error_not_a_folder",
            Self::NotEmpty => "files.error_not_empty",
            Self::Name => "files.error_name",
            Self::NoSpace => "files.error_no_space",
            Self::Unsupported => "files.error_unsupported",
            Self::TimedOut => "files.error_timed_out",
            Self::NotTrashed => "files.error_not_trashed",
            Self::Incomplete => "files.error_incomplete",
            Self::Changed => "files.error_changed",
            Self::NotTheSame => "files.error_not_the_same",
            Self::FolderLink => "files.error_folder_link",
            Self::Special => "files.error_special",
            Self::Refused => "files.error_refused",
            Self::NoData => "files.error_no_data",
            Self::Closed => "files.error_closed",
            Self::Other => "files.error_other",
        }
    }
}

/// Why something with files did not work: a text for the user, and the raw
/// message for its details.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}: {detail}", kind.text_key())]
pub struct FileError {
    pub kind: FileErrorKind,
    pub detail: String,
}

impl FileError {
    pub fn new(kind: FileErrorKind, detail: impl ToString) -> Self {
        Self {
            kind,
            detail: clean(&detail.to_string()),
        }
    }

    pub fn closed() -> Self {
        Self::new(FileErrorKind::Closed, "")
    }
}

impl From<std::io::Error> for FileError {
    fn from(error: std::io::Error) -> Self {
        use std::io::ErrorKind as Io;
        let kind = match error.kind() {
            Io::NotFound => FileErrorKind::NotFound,
            Io::PermissionDenied | Io::ReadOnlyFilesystem => FileErrorKind::Denied,
            Io::AlreadyExists => FileErrorKind::Exists,
            Io::NotADirectory => FileErrorKind::NotAFolder,
            Io::DirectoryNotEmpty => FileErrorKind::NotEmpty,
            Io::InvalidFilename => FileErrorKind::Name,
            Io::StorageFull | Io::QuotaExceeded => FileErrorKind::NoSpace,
            Io::Unsupported => FileErrorKind::Unsupported,
            Io::TimedOut => FileErrorKind::TimedOut,
            _ => FileErrorKind::Other,
        };
        Self::new(kind, error)
    }
}

/// As the web view gets it: the key of a text and the raw message.
impl Serialize for FileError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Reply<'a> {
            key: &'static str,
            detail: &'a str,
            closed: bool,
        }
        Reply {
            key: self.kind.text_key(),
            detail: &self.detail,
            closed: self.kind == FileErrorKind::Closed,
        }
        .serialize(serializer)
    }
}

/// A file that is read in order. Dropping it closes it.
#[async_trait]
pub trait FileReader: Send {
    /// The next piece, `None` at the end of the file.
    async fn read(&mut self) -> Result<Option<Vec<u8>>, FileError>;

    /// About the open file, as it is now.
    async fn meta(&mut self) -> Result<Meta, FileError>;
}

/// A file that is written in order. Dropping it closes it, and nobody
/// knows then what of the last pieces arrived.
#[async_trait]
pub trait FileWriter: Send {
    /// The size a piece should have.
    fn piece(&self) -> usize;

    /// Sends the next piece. An error may be about one sent before.
    async fn write(&mut self, piece: Vec<u8>) -> Result<(), FileError>;

    /// How many of the bytes sent the server has confirmed.
    fn confirmed(&self) -> u64;

    /// Waits until the server confirmed everything and closed the file.
    /// Gives it the date `modified` if the server can do that. Returns
    /// what the file is then.
    async fn finish(&mut self, modified: Option<i64>) -> Result<Meta, FileError>;
}

/// Where the writing of a file starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// A new file; fails if there is something already.
    New,
    /// At the beginning. What was there is gone.
    Over,
    /// At this position of the file that is there.
    At(u64),
}

/// The files of a server. Paths and names are texts of [`name`].
#[async_trait]
pub trait RemoteFs: Send + Sync {
    fn capabilities(&self) -> Capabilities;

    /// Several things can be done at the same time without waiting for
    /// each other.
    fn is_shared(&self) -> bool {
        false
    }

    /// The dates in a list are as exact as those of a single file.
    fn lists_exactly(&self) -> bool {
        true
    }

    /// Fails if `folder`, which a list called a folder, is a link to one.
    /// For servers whose lists do not tell the difference.
    async fn check_folder(&self, _folder: &str) -> Result<(), FileError> {
        Ok(())
    }

    /// Opens a file to read it from a position on. `size` is what it is
    /// thought to have, so that no time is lost asking.
    async fn read(
        &self,
        path: &str,
        _from: u64,
        _size: Option<u64>,
    ) -> Result<Box<dyn FileReader>, FileError> {
        Err(FileError::new(FileErrorKind::Unsupported, path))
    }

    async fn write(&self, path: &str, _start: Start) -> Result<Box<dyn FileWriter>, FileError> {
        Err(FileError::new(FileErrorKind::Unsupported, path))
    }

    /// The path of `name` in `folder`. Fails for a name that would lead
    /// anywhere else.
    fn join(&self, folder: &str, name: &str) -> Result<String, FileError> {
        if !name::is_plain(name) {
            return Err(FileError::new(FileErrorKind::Name, name));
        }
        let slash = if folder.ends_with('/') { "" } else { "/" };
        Ok(format!("{folder}{slash}{name}"))
    }

    /// Whether something new can have the name.
    fn allows(&self, name: &str) -> bool {
        name::is_plain(name)
    }

    /// The folders on the way to `path`, itself the last one.
    fn crumbs(&self, path: &str) -> Vec<Crumb> {
        let mut crumbs = vec![Crumb {
            name: "/".into(),
            path: "/".into(),
        }];
        let mut walked = String::new();
        for name in path.split('/').filter(|name| !name.is_empty()) {
            walked.push('/');
            walked.push_str(name);
            crumbs.push(Crumb {
                name: name.into(),
                path: walked.clone(),
            });
        }
        crumbs
    }

    /// The folder the user means by `typed` while in `folder`: `~` is the
    /// home folder, and so is nothing at all.
    async fn locate(&self, folder: &str, typed: &str) -> Result<String, FileError> {
        let from_home = match typed.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => Some(rest),
            _ => typed.is_empty().then_some(""),
        };
        Ok(match from_home {
            Some(rest) => normal(&format!("{}/{rest}", self.home().await?)),
            None if typed.starts_with('/') => normal(typed),
            None => normal(&format!("{folder}/{typed}")),
        })
    }

    async fn home(&self) -> Result<String, FileError>;

    /// Everything in a folder but `.` and `..`, in any order.
    async fn list(&self, folder: &str) -> Result<Vec<Entry>, FileError>;

    /// About `path` itself, also if it is a link.
    async fn stat(&self, path: &str) -> Result<Meta, FileError>;

    /// About what `path` leads to.
    async fn stat_target(&self, path: &str) -> Result<Meta, FileError>;

    /// Where a link leads, as it is written in it.
    async fn read_link(&self, path: &str) -> Result<String, FileError>;

    async fn create_folder(&self, path: &str) -> Result<(), FileError>;

    /// Creates an empty file; fails if there is something already.
    async fn create_file(&self, path: &str) -> Result<(), FileError>;

    async fn create_link(&self, path: &str, target: &str) -> Result<(), FileError>;

    /// Renames or moves. What is at `to` may be lost, see [`rename`].
    async fn rename(&self, from: &str, to: &str) -> Result<(), FileError>;

    /// Removes a file or a link, not what the link leads to.
    async fn remove_file(&self, path: &str) -> Result<(), FileError>;

    /// Removes an empty folder.
    async fn remove_folder(&self, path: &str) -> Result<(), FileError>;

    async fn set_mode(&self, path: &str, mode: u32) -> Result<(), FileError>;

    /// Waits until the connection is lost, and tells why.
    async fn closed(&self) -> ConnectError;
}

/// `path` without `.`, `..` and empty steps.
fn normal(path: &str) -> String {
    let mut steps = Vec::new();
    for step in path.split('/') {
        match step {
            "" | "." => {}
            ".." => {
                steps.pop();
            }
            step => steps.push(step),
        }
    }
    format!("/{}", steps.join("/"))
}

/// A folder as a panel shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listing {
    pub path: String,
    pub crumbs: Vec<Crumb>,
    pub entries: Vec<Entry>,
    pub capabilities: Capabilities,
}

/// Reads the folder `typed` names, see [`RemoteFs::locate`].
pub async fn open(fs: &dyn RemoteFs, folder: &str, typed: &str) -> Result<Listing, FileError> {
    let path = fs.locate(folder, typed).await?;
    let mut entries = fs.list(&path).await?;
    // What a link leads to is worth waiting for, but not for thousands.
    let links: Vec<(usize, String)> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.meta.kind == Kind::Link)
        .filter_map(|(index, entry)| Some((index, fs.join(&path, &entry.name).ok()?)))
        .take(match fs.is_shared() {
            true => MOST_LINKS,
            false => MOST_LINKS_SLOWLY,
        })
        .collect();
    let behind: Vec<usize> = stream::iter(links)
        .map(|(index, link)| async move {
            let meta = fs.stat_target(&link).await.ok()?;
            (meta.kind == Kind::Folder).then_some(index)
        })
        .buffer_unordered(LINKS_AT_ONCE)
        .filter_map(std::future::ready)
        .collect()
        .await;
    for index in behind {
        if let Some(entry) = entries.get_mut(index) {
            entry.to_folder = true;
        }
    }
    Ok(Listing {
        crumbs: fs.crumbs(&path),
        capabilities: fs.capabilities(),
        path,
        entries,
    })
}

/// What can be created in a folder.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum New {
    Folder,
    File,
    Link { target: String },
}

/// The path for something new called `name`; fails if there is something.
async fn free_path(fs: &dyn RemoteFs, folder: &str, name: &str) -> Result<String, FileError> {
    if !fs.allows(name) {
        return Err(FileError::new(FileErrorKind::Name, name));
    }
    let path = fs.join(folder, name)?;
    match fs.stat(&path).await {
        Ok(_) => Err(FileError::new(FileErrorKind::Exists, &path)),
        Err(error) if error.kind == FileErrorKind::NotFound => Ok(path),
        Err(error) => Err(error),
    }
}

pub async fn create(
    fs: &dyn RemoteFs,
    folder: &str,
    name: &str,
    new: &New,
) -> Result<(), FileError> {
    let path = free_path(fs, folder, name).await?;
    match new {
        New::Folder => fs.create_folder(&path).await,
        New::File => fs.create_file(&path).await,
        New::Link { target } => fs.create_link(&path, target).await,
    }
}

/// Renames within `folder`. Many systems replace a file that has the new
/// name, so it is looked for first.
pub async fn rename(
    fs: &dyn RemoteFs,
    folder: &str,
    from: &str,
    to: &str,
) -> Result<(), FileError> {
    if from == to {
        return Ok(());
    }
    let source = fs.join(folder, from)?;
    let target = match free_path(fs, folder, to).await {
        // Where upper and lower case are the same, the file itself has the
        // new name already.
        Err(error)
            if error.kind == FileErrorKind::Exists
                && from.to_lowercase() == to.to_lowercase()
                && !fs.list(folder).await?.iter().any(|e| e.name == to) =>
        {
            fs.join(folder, to)?
        }
        target => target?,
    };
    fs.rename(&source, &target).await
}

/// Moves files into another folder of the same disk. Stops at the first
/// one that cannot be moved.
pub async fn relocate(
    fs: &dyn RemoteFs,
    folder: &str,
    names: &[String],
    to: &str,
) -> Result<(), FileError> {
    for name in names {
        let source = fs.join(folder, name)?;
        let target = free_path(fs, to, name).await?;
        fs.rename(&source, &target).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_made_simple() {
        for (path, simple) in [
            ("/", "/"),
            ("", "/"),
            ("/a//b/./c/", "/a/b/c"),
            ("/a/../../b", "/b"),
            ("/home/me/~x", "/home/me/~x"),
        ] {
            assert_eq!(normal(path), simple);
        }
    }

    #[test]
    fn errors_carry_a_text_and_the_raw_message() {
        let error = FileError::from(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert_eq!(error.kind, FileErrorKind::Denied);
        let json = toml::Value::try_from(&error).unwrap();
        assert_eq!(json["key"].as_str(), Some("files.error_denied"));
        assert_eq!(json["closed"].as_bool(), Some(false));
    }

    #[test]
    fn every_error_has_a_text() {
        use FileErrorKind::*;
        for kind in [
            NotFound,
            Denied,
            Exists,
            NotAFolder,
            NotEmpty,
            Name,
            NoSpace,
            Unsupported,
            TimedOut,
            NotTrashed,
            Incomplete,
            Changed,
            NotTheSame,
            FolderLink,
            Special,
            Refused,
            NoData,
            Closed,
            Other,
        ] {
            let key = kind.text_key();
            let texts = crate::i18n::texts(crate::config::Language::En);
            assert!(texts.contains_key(key), "no text for {key}");
        }
    }
}
