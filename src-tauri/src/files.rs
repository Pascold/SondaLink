//! Commands for the files of servers and of this computer. The web view
//! names a place, a folder and the names in it; it never puts paths
//! together itself, and no content of a file goes through it.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use sondalink_core::files::local::{to_path, LocalFs};
use sondalink_core::files::tree::{self, Inside, Job, Progress, Report};
use sondalink_core::files::{self, FileError, FileErrorKind, Listing, New, RemoteFs};
use sondalink_core::session::sane_bookmarks;
use sondalink_core::worker::RequestId;
use tauri::ipc::Channel;
use tauri::State;

use crate::commands::AppState;
use crate::sessions::Connections;
use crate::terminals::Place;
use crate::trash;

/// The window hears this often how far a long work is.
const TICK: Duration = Duration::from_millis(200);

/// Whose files.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Disk {
    Local,
    /// The files a request opened.
    Remote {
        request: RequestId,
    },
}

/// A folder to open, seen from the one that is shown.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Goal {
    /// The folder itself, again.
    Same,
    /// One in it.
    Child { name: String },
    /// Whatever the user means by this; nothing is the home folder.
    Typed { text: String },
}

/// Files of one folder.
#[derive(Debug, Deserialize)]
pub struct Chosen {
    pub disk: Disk,
    pub folder: String,
    pub names: Vec<String>,
}

impl Connections {
    fn disk(&self, disk: Disk) -> Result<Arc<dyn RemoteFs>, FileError> {
        match disk {
            Disk::Local => Ok(Arc::new(LocalFs)),
            Disk::Remote { request } => self.worker().files(request).ok_or_else(FileError::closed),
        }
    }
}

/// Long work that goes on, by the number the window gave it.
#[derive(Default)]
pub struct Jobs(Mutex<HashMap<u64, Arc<Job>>>);

impl Jobs {
    fn all(&self) -> MutexGuard<'_, HashMap<u64, Arc<Job>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn stop_all(&self) {
        self.all().values().for_each(|job| job.stop());
    }

    /// Runs `work` as job `id` and tells how far it is.
    async fn run<F: Future<Output = ()>>(
        &self,
        id: u64,
        progress: Channel<Progress>,
        work: impl FnOnce(Arc<Job>) -> F,
    ) -> Report {
        let job = Arc::new(Job::default());
        self.all().insert(id, job.clone());
        let tell = async {
            let mut last = Progress::default();
            loop {
                tokio::time::sleep(TICK).await;
                let now = job.progress();
                if now != last {
                    // Without a window nobody waits for it.
                    let _ = progress.send(now);
                    last = now;
                }
            }
        };
        tokio::select! {
            () = work(job.clone()) => {}
            () = tell => {}
        }
        self.all().remove(&id);
        job.report()
    }
}

/// Opens the files of a server. How it goes comes as events of the worker;
/// the error is a translated message.
#[tauri::command]
pub fn open_files(
    state: State<'_, AppState>,
    connections: State<'_, Connections>,
    request: RequestId,
    place: Place,
) -> Result<(), String> {
    match place {
        Place::Beside { request: beside } => {
            connections.worker().open_files_beside(request, beside);
        }
        place => {
            let target = place.target(&state)?;
            connections.worker().open_files(request, target);
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn list_files(
    connections: State<'_, Connections>,
    disk: Disk,
    folder: String,
    goal: Goal,
) -> Result<Listing, FileError> {
    let fs = connections.disk(disk)?;
    match goal {
        Goal::Same => files::open(&*fs, &folder, ".").await,
        // A folder can have a name that means something when typed.
        Goal::Child { name } => files::open(&*fs, &fs.join(&folder, &name)?, ".").await,
        Goal::Typed { text } => files::open(&*fs, &folder, &text).await,
    }
}

#[tauri::command]
pub async fn create_file(
    connections: State<'_, Connections>,
    disk: Disk,
    folder: String,
    name: String,
    new: New,
) -> Result<(), FileError> {
    let fs = connections.disk(disk)?;
    files::create(&*fs, &folder, &name, &new).await
}

#[tauri::command]
pub async fn rename_file(
    connections: State<'_, Connections>,
    disk: Disk,
    folder: String,
    from: String,
    to: String,
) -> Result<(), FileError> {
    let fs = connections.disk(disk)?;
    files::rename(&*fs, &folder, &from, &to).await
}

/// Moves files into another folder of the same disk.
#[tauri::command]
pub async fn move_files(
    connections: State<'_, Connections>,
    chosen: Chosen,
    to: String,
) -> Result<(), FileError> {
    let fs = connections.disk(chosen.disk)?;
    files::relocate(&*fs, &chosen.folder, &chosen.names, &to).await
}

/// The path of a folder in another, for something that is dropped on it.
#[tauri::command]
pub fn folder_in(
    connections: State<'_, Connections>,
    disk: Disk,
    folder: String,
    name: String,
) -> Result<String, FileError> {
    connections.disk(disk)?.join(&folder, &name)
}

/// Where a link leads.
#[tauri::command]
pub async fn read_link(
    connections: State<'_, Connections>,
    disk: Disk,
    folder: String,
    name: String,
) -> Result<String, FileError> {
    let fs = connections.disk(disk)?;
    fs.read_link(&fs.join(&folder, &name)?).await
}

/// The paths of the chosen files.
fn paths(fs: &dyn RemoteFs, chosen: &Chosen) -> Result<Vec<String>, FileError> {
    let names = chosen.names.iter();
    names.map(|name| fs.join(&chosen.folder, name)).collect()
}

/// Counts the chosen files and everything in the folders.
#[tauri::command]
pub async fn measure_files(
    connections: State<'_, Connections>,
    jobs: State<'_, Jobs>,
    job: u64,
    chosen: Chosen,
    progress: Channel<Progress>,
) -> Result<Report, FileError> {
    let fs = connections.disk(chosen.disk)?;
    let paths = paths(&*fs, &chosen)?;
    let work = |job: Arc<Job>| async move { tree::measure(&*fs, paths, &job).await };
    Ok(jobs.run(job, progress, work).await)
}

/// Deletes the chosen files: those of a server for good, those of this
/// computer to the trash.
#[tauri::command]
pub async fn delete_files(
    window: tauri::WebviewWindow,
    connections: State<'_, Connections>,
    jobs: State<'_, Jobs>,
    job: u64,
    chosen: Chosen,
    progress: Channel<Progress>,
) -> Result<Report, FileError> {
    let fs = connections.disk(chosen.disk)?;
    let paths = paths(&*fs, &chosen)?;
    if fs.capabilities().trash {
        return throw_away(paths, owner(&window)).await;
    }
    let work = |job: Arc<Job>| async move { tree::delete(&*fs, paths, &job).await };
    Ok(jobs.run(job, progress, work).await)
}

#[cfg(windows)]
fn owner(window: &tauri::WebviewWindow) -> isize {
    window.hwnd().map_or(0, |window| window.0 as isize)
}

#[cfg(not(windows))]
fn owner(_window: &tauri::WebviewWindow) -> isize {
    0
}

/// Moves files of this computer to the trash.
async fn throw_away(paths: Vec<String>, owner: isize) -> Result<Report, FileError> {
    let work = move || {
        let job = Job::default();
        let moved = trash::put(paths.iter().map(|path| to_path(path)).collect(), owner);
        if let Err(error) = &moved {
            tracing::warn!("the trash: {error}");
        }
        let detail = moved.err().unwrap_or_default();
        let mut report = job.report();
        for path in &paths {
            // The system may have asked, and the user said no.
            if to_path(path).symlink_metadata().is_ok() {
                job.failed(path, FileError::new(FileErrorKind::NotTrashed, &detail));
            } else {
                report.done.files += 1;
            }
        }
        let failed = job.report();
        report.done.failed = failed.done.failed;
        report.failures = failed.failures;
        report
    };
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| FileError::new(FileErrorKind::Other, error))
}

/// Changes the permissions of the chosen files, and of what is inside.
#[tauri::command]
pub async fn change_mode(
    connections: State<'_, Connections>,
    jobs: State<'_, Jobs>,
    job: u64,
    chosen: Chosen,
    mode: u32,
    inside: Inside,
    progress: Channel<Progress>,
) -> Result<Report, FileError> {
    let fs = connections.disk(chosen.disk)?;
    let paths = paths(&*fs, &chosen)?;
    let work =
        |job: Arc<Job>| async move { tree::chmod(&*fs, paths, mode & 0o7777, inside, &job).await };
    Ok(jobs.run(job, progress, work).await)
}

/// Stops a long work; what is done stays done.
#[tauri::command]
pub fn stop_job(jobs: State<'_, Jobs>, job: u64) {
    if let Some(job) = jobs.all().get(&job) {
        job.stop();
    }
}

/// The bookmarks of this computer.
#[tauri::command]
pub fn bookmarks(state: State<'_, AppState>) -> Vec<String> {
    state.config().bookmarks.clone()
}

/// Saves the bookmarks of session `id`, or those of this computer.
#[tauri::command(async)]
pub fn save_bookmarks(
    state: State<'_, AppState>,
    id: Option<String>,
    bookmarks: Vec<String>,
) -> Result<(), String> {
    state.save_bookmarks(id.as_deref(), bookmarks)
}

impl AppState {
    fn save_bookmarks(&self, id: Option<&str>, bookmarks: Vec<String>) -> Result<(), String> {
        let bookmarks = sane_bookmarks(bookmarks);
        self.change_config(|config| match id {
            None => config.bookmarks = bookmarks,
            Some(id) => {
                if let Some(session) = config.sessions.iter_mut().find(|s| s.id == id) {
                    session.bookmarks = bookmarks;
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_tells_how_it_went() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), "123").unwrap();
        let folder = dir.path().display().to_string();
        let jobs = Jobs::default();
        let work = |job: Arc<Job>| async move { tree::measure(&LocalFs, vec![folder], &job).await };
        let progress = Channel::new(|_| Ok(()));
        let report = tauri::async_runtime::block_on(jobs.run(1, progress, work));
        assert_eq!((report.done.files, report.done.bytes), (1, 3));
        assert!(jobs.all().is_empty());
    }
}
