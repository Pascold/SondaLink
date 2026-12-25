//! Work on whole folders: counting, deleting and changing permissions.
//! Links are never followed, so nothing outside the chosen files changes
//! and no walk goes in circles.

use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use futures_util::{stream, StreamExt as _};
use serde::{Deserialize, Serialize};

use super::{FileError, FileErrorKind, Kind, Meta, RemoteFs};

/// Requests on their way at the same time, so that a slow line does not
/// make each file wait for the one before it.
const FOLDERS_AT_ONCE: usize = 8;
const FILES_AT_ONCE: usize = 16;

/// Failures told one by one; the others are only counted.
const MOST_FAILURES: usize = 100;

/// Deeper than any folder someone made on purpose.
const DEEPEST: usize = 1000;

/// A file that something did not work with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub path: String,
    pub error: FileError,
}

/// How far some work is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub failed: u64,
}

/// How some work ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub done: Progress,
    /// The first ones.
    pub failures: Vec<Failure>,
    /// The user stopped it, or the connection was lost.
    pub stopped: bool,
}

/// Some work that goes on: its counters, and the wish to stop it.
#[derive(Debug, Default)]
pub struct Job {
    stop: AtomicBool,
    files: AtomicU64,
    folders: AtomicU64,
    bytes: AtomicU64,
    failed: AtomicU64,
    failures: Mutex<Vec<Failure>>,
}

impl Job {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn progress(&self) -> Progress {
        Progress {
            files: self.files.load(Ordering::Relaxed),
            folders: self.folders.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
        }
    }

    pub fn report(&self) -> Report {
        let failures = self.failures.lock();
        Report {
            done: self.progress(),
            failures: failures.unwrap_or_else(PoisonError::into_inner).clone(),
            stopped: self.stopped(),
        }
    }

    pub fn failed(&self, path: &str, error: FileError) {
        // Nothing works any more without a connection.
        if error.kind == FileErrorKind::Closed {
            self.stop();
        }
        self.failed.fetch_add(1, Ordering::Relaxed);
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        if failures.len() < MOST_FAILURES {
            failures.push(Failure {
                path: path.to_owned(),
                error,
            });
        }
    }

    /// Counts something that is done, or its failure.
    fn count(&self, path: &str, meta: &Meta, result: Result<(), FileError>) {
        match result {
            Err(error) => self.failed(path, error),
            Ok(()) if meta.kind == Kind::Folder => {
                self.folders.fetch_add(1, Ordering::Relaxed);
            }
            Ok(()) => {
                self.files.fetch_add(1, Ordering::Relaxed);
                if meta.kind == Kind::File {
                    let size = meta.size.unwrap_or_default();
                    self.bytes.fetch_add(size, Ordering::Relaxed);
                }
            }
        }
    }
}

/// Does `act` with every file and link in `paths` and below. Returns the
/// folders, those that are deeper later.
async fn walk<F: Future<Output = ()>>(
    fs: &dyn RemoteFs,
    paths: Vec<String>,
    job: &Job,
    act: impl Fn(String, Meta) -> F,
) -> Vec<Vec<(String, Meta)>> {
    let act = &act;
    let mut level: Vec<(String, Meta)> = stream::iter(paths)
        .map(|path| async move {
            if job.stopped() {
                return None;
            }
            // The list the user chose from may be old: a folder could have
            // become a link.
            match fs.stat(&path).await {
                Ok(meta) if meta.kind == Kind::Folder => return Some((path, meta)),
                Ok(meta) => act(path, meta).await,
                Err(error) => job.failed(&path, error),
            }
            None
        })
        .buffer_unordered(FILES_AT_ONCE)
        .filter_map(std::future::ready)
        .collect()
        .await;
    let mut levels = Vec::new();
    while !level.is_empty() && !job.stopped() {
        if levels.len() == DEEPEST {
            for (path, _) in level {
                job.failed(&path, FileError::new(FileErrorKind::Other, "too deep"));
            }
            break;
        }
        let folders: Vec<String> = level.iter().map(|(path, _)| path.clone()).collect();
        let deeper = stream::iter(folders)
            .map(|folder| async move {
                let mut folders = Vec::new();
                if job.stopped() {
                    return folders;
                }
                let listed = match fs.check_folder(&folder).await {
                    Ok(()) => fs.list(&folder).await,
                    Err(error) => Err(error),
                };
                let entries = match listed {
                    Ok(entries) => entries,
                    Err(error) => {
                        job.failed(&folder, error);
                        return folders;
                    }
                };
                let mut files = Vec::new();
                for entry in entries {
                    match fs.join(&folder, &entry.name) {
                        Ok(path) if entry.meta.kind == Kind::Folder => {
                            folders.push((path, entry.meta));
                        }
                        Ok(path) => files.push((path, entry.meta)),
                        Err(error) => job.failed(&folder, error),
                    }
                }
                stream::iter(files)
                    .for_each_concurrent(FILES_AT_ONCE, |(path, meta)| async move {
                        if !job.stopped() {
                            act(path, meta).await;
                        }
                    })
                    .await;
                folders
            })
            .buffer_unordered(FOLDERS_AT_ONCE)
            .concat()
            .await;
        levels.push(std::mem::replace(&mut level, deeper));
    }
    levels
}

/// Does `act` with the folders of [`walk`], the deepest first.
async fn from_the_deepest<F: Future<Output = Result<(), FileError>>>(
    levels: Vec<Vec<(String, Meta)>>,
    job: &Job,
    act: impl Fn(String) -> F,
) {
    let act = &act;
    for level in levels.into_iter().rev() {
        stream::iter(level)
            .for_each_concurrent(FILES_AT_ONCE, |(path, meta)| async move {
                if !job.stopped() {
                    job.count(&path, &meta, act(path.clone()).await);
                }
            })
            .await;
    }
}

/// Counts what is in `paths` and below.
pub async fn measure(fs: &dyn RemoteFs, paths: Vec<String>, job: &Job) {
    let act = |path: String, meta| async move { job.count(&path, &meta, Ok(())) };
    let levels = walk(fs, paths, job, act).await;
    let folders = levels.iter().map(Vec::len).sum::<usize>();
    job.folders.fetch_add(folders as u64, Ordering::Relaxed);
}

/// Deletes `paths` with everything in them. What cannot be deleted does
/// not keep the rest.
pub async fn delete(fs: &dyn RemoteFs, paths: Vec<String>, job: &Job) {
    let act = |path: String, meta: Meta| async move {
        job.count(&path, &meta, fs.remove_file(&path).await);
    };
    let levels = walk(fs, paths, job, act).await;
    from_the_deepest(
        levels,
        job,
        |path| async move { fs.remove_folder(&path).await },
    )
    .await;
}

/// What gets new permissions besides the chosen files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Inside {
    /// Nothing: only the chosen files and folders themselves.
    Nothing,
    Everything,
    /// Only files, chosen or in the chosen folders.
    Files,
    Folders,
}

/// Gives `paths` the permissions `mode`. Links have none of their own and
/// are left out, except chosen ones without `inside`: there the server
/// changes what they lead to.
pub async fn chmod(fs: &dyn RemoteFs, paths: Vec<String>, mode: u32, inside: Inside, job: &Job) {
    if inside == Inside::Nothing {
        let meta = Meta {
            kind: Kind::Other,
            size: None,
            modified: None,
            mode: None,
        };
        for path in paths {
            if !job.stopped() {
                job.count(&path, &meta, fs.set_mode(&path, mode).await);
            }
        }
        return;
    }
    let act = |path: String, meta: Meta| async move {
        if meta.kind != Kind::Link && inside != Inside::Folders {
            job.count(&path, &meta, fs.set_mode(&path, mode).await);
        }
    };
    // The folders come last: without the right to enter them their files
    // could not be reached.
    let levels = walk(fs, paths, job, act).await;
    if inside != Inside::Files {
        from_the_deepest(
            levels,
            job,
            |path| async move { fs.set_mode(&path, mode).await },
        )
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::super::local::LocalFs;
    use super::*;

    /// The commands of the window run on any thread.
    #[test]
    fn the_work_can_move_between_threads() {
        fn movable<T: Send>(_: T) {}
        let job = Job::default();
        movable(measure(&LocalFs, Vec::new(), &job));
        movable(delete(&LocalFs, Vec::new(), &job));
        movable(chmod(&LocalFs, Vec::new(), 0, Inside::Files, &job));
    }
}
