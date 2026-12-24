//! The files of this computer.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use async_trait::async_trait;

use super::{
    name, Capabilities, Entry, FileError, FileErrorKind, FileReader, FileWriter, Kind, Meta,
    RemoteFs, Start,
};
use crate::connect::ConnectError;

mod flow;

/// The disks of this computer. As they work without a network, but can be
/// slow all the same, everything runs where it may block.
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalFs;

/// The path of a list of all drives, which Windows has no path for.
#[cfg(windows)]
const COMPUTER: &str = "\\";

pub fn to_path(path: &str) -> PathBuf {
    PathBuf::from(name::to_os(path))
}

fn to_text(path: &Path) -> String {
    name::from_os(path.as_os_str())
}

fn meta_of(metadata: &Metadata) -> Meta {
    let kind = metadata.file_type();
    let modified = metadata.modified().ok().map(|time| {
        let seconds = |d: std::time::Duration| i64::try_from(d.as_secs()).unwrap_or(i64::MAX);
        match time.duration_since(UNIX_EPOCH) {
            Ok(after) => seconds(after),
            Err(before) => -seconds(before.duration()),
        }
    });
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::MetadataExt as _;
        Some(metadata.mode() & 0o7777)
    };
    #[cfg(not(unix))]
    let mode = None;
    Meta {
        kind: if kind.is_symlink() {
            Kind::Link
        } else if kind.is_dir() {
            Kind::Folder
        } else if kind.is_file() {
            Kind::File
        } else {
            Kind::Other
        },
        size: kind.is_file().then_some(metadata.len()),
        modified,
        mode,
    }
}

fn list(folder: &Path) -> Result<Vec<Entry>, FileError> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = name::from_os(&entry.file_name());
        // A file that is just being deleted is still worth a line.
        let entry = match entry.metadata() {
            Ok(metadata) => {
                let mut entry = Entry::new(name, meta_of(&metadata));
                entry.hidden |= is_hidden(&metadata);
                entry
            }
            Err(_) => Entry::new(
                name,
                Meta {
                    kind: Kind::Other,
                    size: None,
                    modified: None,
                    mode: None,
                },
            ),
        };
        entries.push(entry);
    }
    Ok(entries)
}

#[cfg(windows)]
fn is_hidden(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    metadata.file_attributes() & (HIDDEN | SYSTEM) != 0
}

#[cfg(not(windows))]
fn is_hidden(_metadata: &Metadata) -> bool {
    false
}

/// The drives, without touching them: one without a disk or a network
/// would keep everyone waiting.
#[cfg(windows)]
fn drives() -> Vec<Entry> {
    // SAFETY: takes nothing and only returns a number.
    let drives = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
    let meta = Meta {
        kind: Kind::Folder,
        size: None,
        modified: None,
        mode: None,
    };
    ('A'..='Z')
        .enumerate()
        .filter(|(index, _)| drives & (1 << index) != 0)
        .map(|(_, letter)| Entry::new(format!("{letter}:"), meta))
        .collect()
}

/// `path` with everything in it that is `..`, `.` or relative worked out,
/// without asking the disk.
#[cfg(windows)]
fn locate(folder: &str, typed: &str, home: &str) -> Result<String, FileError> {
    let typed = typed.trim();
    if typed == COMPUTER || (folder == COMPUTER && typed == ".") {
        return Ok(COMPUTER.into());
    }
    let is_drive = |text: &str| {
        let mut chars = text.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.as_str() == ":"
    };
    let path = match typed.strip_prefix('~') {
        _ if typed.is_empty() => home.to_owned(),
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => format!("{home}{rest}"),
        // Alone it would be the folder this program was started in.
        _ if is_drive(typed) => format!("{typed}\\"),
        _ => to_text(&to_path(folder).join(to_path(typed))),
    };
    Ok(to_text(&std::path::absolute(to_path(&path))?))
}

#[cfg(not(windows))]
fn locate(folder: &str, typed: &str, home: &str) -> Result<String, FileError> {
    let path = match typed.strip_prefix('~') {
        _ if typed.is_empty() => home.to_owned(),
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{home}/{rest}"),
        _ if typed.starts_with('/') => typed.to_owned(),
        _ => format!("{folder}/{typed}"),
    };
    Ok(super::normal(&path))
}

fn home() -> Result<String, FileError> {
    std::env::home_dir()
        .map(|home| to_text(&home))
        .ok_or_else(|| FileError::new(FileErrorKind::NotFound, "there is no home folder"))
}

/// Runs `work` where it may block.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, FileError> + Send + 'static,
) -> Result<T, FileError> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| Err(FileError::new(FileErrorKind::Other, error)))
}

#[async_trait]
impl RemoteFs for LocalFs {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            chmod: cfg!(unix),
            // On Windows only administrators may.
            symlink: cfg!(unix),
            trash: true,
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
        let path = to_path(path);
        let reader = blocking(move || flow::Reader::open(&path, from, size)).await?;
        Ok(Box::new(reader))
    }

    async fn write(&self, path: &str, start: Start) -> Result<Box<dyn FileWriter>, FileError> {
        let path = to_path(path);
        let writer = blocking(move || flow::Writer::open(&path, start)).await?;
        Ok(Box::new(writer))
    }

    #[cfg(windows)]
    fn join(&self, folder: &str, name: &str) -> Result<String, FileError> {
        if folder == COMPUTER {
            return locate("", name, "");
        }
        // Windows would take `a.` for `a`, which is another file.
        if !name::is_allowed(name, true) {
            return Err(FileError::new(FileErrorKind::Name, name));
        }
        let slash = if folder.ends_with('\\') { "" } else { "\\" };
        Ok(format!("{folder}{slash}{name}"))
    }

    fn allows(&self, name: &str) -> bool {
        name::is_allowed(name, cfg!(windows))
    }

    #[cfg(windows)]
    fn crumbs(&self, path: &str) -> Vec<super::Crumb> {
        use std::path::Component;
        let mut crumbs = vec![super::Crumb {
            // The window has a word for it.
            name: String::new(),
            path: COMPUTER.into(),
        }];
        if path == COMPUTER {
            return crumbs;
        }
        let mut walked = PathBuf::new();
        for component in to_path(path).components() {
            walked.push(component);
            match component {
                Component::RootDir => {
                    if let Some(drive) = crumbs.last_mut() {
                        drive.path = to_text(&walked);
                    }
                }
                component => crumbs.push(super::Crumb {
                    name: name::from_os(component.as_os_str()),
                    path: to_text(&walked),
                }),
            }
        }
        crumbs
    }

    async fn locate(&self, folder: &str, typed: &str) -> Result<String, FileError> {
        let home = home().unwrap_or_default();
        locate(folder, typed, &home)
    }

    async fn home(&self) -> Result<String, FileError> {
        home()
    }

    async fn list(&self, folder: &str) -> Result<Vec<Entry>, FileError> {
        #[cfg(windows)]
        if folder == COMPUTER {
            return Ok(drives());
        }
        let folder = to_path(folder);
        blocking(move || list(&folder)).await
    }

    async fn stat(&self, path: &str) -> Result<Meta, FileError> {
        let path = to_path(path);
        blocking(move || Ok(meta_of(&std::fs::symlink_metadata(path)?))).await
    }

    async fn stat_target(&self, path: &str) -> Result<Meta, FileError> {
        let path = to_path(path);
        blocking(move || Ok(meta_of(&std::fs::metadata(path)?))).await
    }

    async fn read_link(&self, path: &str) -> Result<String, FileError> {
        let path = to_path(path);
        blocking(move || Ok(to_text(&std::fs::read_link(path)?))).await
    }

    async fn create_folder(&self, path: &str) -> Result<(), FileError> {
        let path = to_path(path);
        blocking(move || Ok(std::fs::create_dir(path)?)).await
    }

    async fn create_file(&self, path: &str) -> Result<(), FileError> {
        let path = to_path(path);
        blocking(move || Ok(std::fs::File::create_new(path).map(drop)?)).await
    }

    #[cfg(unix)]
    async fn create_link(&self, path: &str, target: &str) -> Result<(), FileError> {
        let (path, target) = (to_path(path), to_path(target));
        blocking(move || Ok(std::os::unix::fs::symlink(target, path)?)).await
    }

    #[cfg(not(unix))]
    async fn create_link(&self, path: &str, _target: &str) -> Result<(), FileError> {
        Err(FileError::new(FileErrorKind::Unsupported, path))
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), FileError> {
        let (from, to) = (to_path(from), to_path(to));
        blocking(move || Ok(std::fs::rename(from, to)?)).await
    }

    async fn remove_file(&self, path: &str) -> Result<(), FileError> {
        let path = to_path(path);
        blocking(move || {
            // Windows knows links to folders from links to files.
            #[cfg(windows)]
            {
                use std::os::windows::fs::FileTypeExt as _;
                if std::fs::symlink_metadata(&path)?
                    .file_type()
                    .is_symlink_dir()
                {
                    return Ok(std::fs::remove_dir(path)?);
                }
            }
            Ok(std::fs::remove_file(path)?)
        })
        .await
    }

    async fn remove_folder(&self, path: &str) -> Result<(), FileError> {
        let path = to_path(path);
        blocking(move || Ok(std::fs::remove_dir(path)?)).await
    }

    #[cfg(unix)]
    async fn set_mode(&self, path: &str, mode: u32) -> Result<(), FileError> {
        use std::os::unix::fs::PermissionsExt as _;
        let path = to_path(path);
        blocking(move || {
            let permissions = std::fs::Permissions::from_mode(mode);
            Ok(std::fs::set_permissions(path, permissions)?)
        })
        .await
    }

    #[cfg(not(unix))]
    async fn set_mode(&self, path: &str, _mode: u32) -> Result<(), FileError> {
        Err(FileError::new(FileErrorKind::Unsupported, path))
    }

    async fn closed(&self) -> ConnectError {
        std::future::pending().await
    }
}

/// A link to a folder. Windows makes junctions for everyone, unlike
/// symbolic links.
#[cfg(test)]
pub(crate) fn link_folder(link: &Path, target: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        // It takes a slash for an option.
        .args([link, target].map(|path| std::path::absolute(path).unwrap()))
        .output()
        .unwrap()
        .status
        .success());
}

#[cfg(test)]
mod tests {
    use super::super::tree::{self, Job};
    use super::super::{create, open, rename, New};
    use super::*;

    struct Desk {
        dir: tempfile::TempDir,
        root: String,
    }

    impl Desk {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = to_text(&std::path::absolute(dir.path()).unwrap());
            Self { dir, root }
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn path(&self, name: &str) -> String {
            LocalFs.join(&self.root, name).unwrap()
        }

        async fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = open(&LocalFs, &self.root, ".")
                .await
                .unwrap()
                .entries
                .into_iter()
                .map(|e| e.name)
                .collect();
            names.sort();
            names
        }
    }

    #[tokio::test]
    async fn folders_are_listed() {
        let desk = Desk::new();
        desk.write("b.txt", "12345");
        desk.write(".hidden", "");
        desk.write("sub/x", "");
        link_folder(&desk.dir.path().join("link"), &desk.dir.path().join("sub"));
        let mut listing = open(&LocalFs, &desk.root, "").await.unwrap();
        assert_eq!(listing.path, home().unwrap());
        listing = open(&LocalFs, &desk.root, "sub/..").await.unwrap();
        assert_eq!(listing.path, desk.root);
        assert_eq!(listing.crumbs.last().unwrap().path, desk.root);
        listing.entries.sort_by(|a, b| a.name.cmp(&b.name));
        let [hidden, file, link, folder] = &listing.entries[..] else {
            panic!("{listing:?}");
        };
        assert!(hidden.hidden && !file.hidden);
        assert_eq!((file.meta.kind, file.meta.size), (Kind::File, Some(5)));
        assert!(file.meta.modified.unwrap() > 1_700_000_000);
        assert_eq!((link.meta.kind, link.to_folder), (Kind::Link, true));
        assert_eq!((folder.meta.kind, folder.to_folder), (Kind::Folder, false));
        let gone = open(&LocalFs, &desk.root, "nothing").await.unwrap_err();
        assert_eq!(gone.kind, FileErrorKind::NotFound);
    }

    #[tokio::test]
    async fn nothing_is_replaced() {
        let desk = Desk::new();
        desk.write("a", "a");
        desk.write("b", "b");
        let error = rename(&LocalFs, &desk.root, "a", "b").await.unwrap_err();
        assert_eq!(error.kind, FileErrorKind::Exists);
        for new in [New::File, New::Folder] {
            let error = create(&LocalFs, &desk.root, "b", &new).await.unwrap_err();
            assert_eq!(error.kind, FileErrorKind::Exists);
        }
        assert_eq!(std::fs::read(desk.dir.path().join("b")).unwrap(), b"b");
        // Another case is another name, or the same file.
        rename(&LocalFs, &desk.root, "a", "A").await.unwrap();
        create(&LocalFs, &desk.root, "new", &New::Folder)
            .await
            .unwrap();
        assert_eq!(desk.names().await, ["A", "b", "new"]);
        for name in ["", "..", "x/y"] {
            let error = rename(&LocalFs, &desk.root, "b", name).await.unwrap_err();
            assert_eq!(error.kind, FileErrorKind::Name);
        }
    }

    #[tokio::test]
    async fn files_move_to_another_folder() {
        let desk = Desk::new();
        for name in ["a", "b", "to/b"] {
            desk.write(name, name);
        }
        let names = ["a".to_owned(), "b".to_owned()];
        let to = desk.path("to");
        let moved = super::super::relocate(&LocalFs, &desk.root, &names, &to).await;
        assert_eq!(moved.unwrap_err().kind, FileErrorKind::Exists);
        assert_eq!(desk.names().await, ["b", "to"]);
        let read = |name| std::fs::read(desk.dir.path().join(name)).unwrap();
        assert_eq!(
            (read("to/a"), read("to/b")),
            (b"a".to_vec(), b"to/b".to_vec())
        );
    }

    #[tokio::test]
    async fn deleting_stops_at_links() {
        let desk = Desk::new();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("keep"), "keep").unwrap();
        for number in 0..40 {
            desk.write(&format!("tree/{}/{number}", number % 3), "123");
        }
        desk.write("other", "");
        link_folder(&desk.dir.path().join("tree/1/out"), outside.path());
        // A link in circles.
        link_folder(
            &desk.dir.path().join("tree/2/up"),
            &desk.dir.path().join("tree"),
        );
        let paths = vec![desk.path("tree")];

        let job = Job::default();
        tree::measure(&LocalFs, paths.clone(), &job).await;
        let counted = job.progress();
        assert_eq!((counted.files, counted.folders), (42, 4));
        assert_eq!((counted.bytes, counted.failed), (120, 0));

        let job = Job::default();
        tree::delete(&LocalFs, paths, &job).await;
        let report = job.report();
        assert_eq!(report.failures, []);
        assert_eq!(report.done, counted);
        assert_eq!(desk.names().await, ["other"]);
        assert!(outside.path().join("keep").exists());
    }

    #[tokio::test]
    async fn failures_do_not_keep_the_rest() {
        let desk = Desk::new();
        desk.write("a", "");
        let job = Job::default();
        let paths = vec![desk.path("gone"), desk.path("a")];
        tree::delete(&LocalFs, paths.clone(), &job).await;
        let report = job.report();
        assert_eq!((report.done.files, report.done.failed), (1, 1));
        assert_eq!(report.failures[0].path, paths[0]);
        assert!(!report.stopped);

        desk.write("a", "");
        let job = Job::default();
        job.stop();
        tree::delete(&LocalFs, vec![desk.path("a")], &job).await;
        assert!(job.report().stopped);
        assert_eq!(desk.names().await, ["a"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn permissions_change_inside_folders() {
        use super::super::tree::Inside;
        use std::os::unix::fs::PermissionsExt as _;
        let desk = Desk::new();
        desk.write("d/e/f", "");
        desk.write("outside", "");
        std::fs::set_permissions(
            desk.dir.path().join("outside"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        std::os::unix::fs::symlink("../outside", desk.dir.path().join("d/link")).unwrap();
        let mode = |name: &str| {
            let metadata = std::fs::metadata(desk.dir.path().join(name)).unwrap();
            metadata.permissions().mode() & 0o7777
        };
        let paths = || vec![desk.path("d")];
        tree::chmod(&LocalFs, paths(), 0o640, Inside::Files, &Job::default()).await;
        tree::chmod(&LocalFs, paths(), 0o750, Inside::Folders, &Job::default()).await;
        assert_eq!(
            [mode("d"), mode("d/e"), mode("d/e/f"), mode("outside")],
            [0o750, 0o750, 0o640, 0o600]
        );
        tree::chmod(&LocalFs, paths(), 0o700, Inside::Nothing, &Job::default()).await;
        assert_eq!([mode("d"), mode("d/e")], [0o700, 0o750]);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_paths_are_understood() {
        for (folder, typed, path) in [
            ("C:\\a", "b", "C:\\a\\b"),
            ("C:\\a", "..", "C:\\"),
            ("C:\\a", "/x/y", "C:\\x\\y"),
            ("C:\\a", "d:", "d:\\"),
            ("C:\\a", "D:/x/../y", "D:\\y"),
            ("C:\\a", "\\\\server\\share\\x", "\\\\server\\share\\x"),
            (COMPUTER, "C:", "C:\\"),
            ("C:\\a", COMPUTER, COMPUTER),
            (COMPUTER, ".", COMPUTER),
        ] {
            assert_eq!(LocalFs.locate(folder, typed).await.unwrap(), path);
        }
        let crumbs = |path| -> Vec<_> {
            let crumbs = LocalFs.crumbs(path);
            crumbs.into_iter().map(|c| (c.name, c.path)).collect()
        };
        let expect = |list: &[(&str, &str)]| -> Vec<_> {
            list.iter()
                .map(|(n, p)| (n.to_string(), p.to_string()))
                .collect()
        };
        assert_eq!(
            crumbs("C:\\a\\b"),
            expect(&[
                ("", "\\"),
                ("C:", "C:\\"),
                ("a", "C:\\a"),
                ("b", "C:\\a\\b")
            ])
        );
        assert_eq!(crumbs(COMPUTER), expect(&[("", "\\")]));
        assert_eq!(crumbs("\\\\s\\share\\x")[1].1, "\\\\s\\share\\");

        let drives = open(&LocalFs, "C:\\", COMPUTER).await.unwrap();
        let drive = drives.entries.iter().find(|e| e.name == "C:").unwrap();
        assert_eq!(LocalFs.join(COMPUTER, &drive.name).unwrap(), "C:\\");
        // Would be another file, or a device.
        for name in ["a.", "nul", "a:b", "..\\x"] {
            assert!(LocalFs.join("C:\\a", name).is_err(), "{name}");
        }
    }
}
