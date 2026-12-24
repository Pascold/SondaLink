//! Commands for transfers. The web view says what goes where and shows the
//! part of the queue that is on the screen; the files themselves never go
//! through it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::Deserialize;
use sondalink_core::files::name::from_os;
use sondalink_core::files::{FileError, FileErrorKind};
use sondalink_core::transfer::{Decision, Direction, ItemId, Move, Row, Summary, Tab, Wanted};
use sondalink_core::worker::RequestId;
use tauri::State;
use tauri_plugin_dialog::DialogExt;

use crate::files::{Chosen, Disk};
use crate::sessions::Connections;

/// The files dropped on the window last. The web view only hears where
/// they fell, and says into which folder they go.
#[derive(Default)]
pub struct Dropped(Mutex<Vec<PathBuf>>);

impl Dropped {
    pub fn keep(&self, paths: Vec<PathBuf>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = paths;
    }

    fn take(&self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn size_of(path: &Path) -> Option<u64> {
    let known = std::fs::metadata(path).ok()?;
    known.is_file().then_some(known.len())
}

/// Files of this computer, each on its way to `to`. Looks at the disk.
fn uploads(paths: Vec<PathBuf>, to: &str) -> Vec<Wanted> {
    let wanted = |path: PathBuf| {
        Some(Wanted {
            direction: Direction::Upload,
            from: from_os(path.parent()?.as_os_str()),
            name: from_os(path.file_name()?),
            to: to.to_owned(),
            size: size_of(&path),
        })
    };
    // A whole drive has no name to give it on the server.
    paths.into_iter().filter_map(wanted).collect()
}

impl Connections {
    fn transfer(&self, request: RequestId, wanted: Vec<Wanted>) -> Result<(), FileError> {
        let origin = self.worker().origin(request);
        let (session, typed) = origin.ok_or_else(FileError::closed)?;
        self.transfers().add(&session, typed, wanted);
        Ok(())
    }
}

/// Copies files from one disk to the other; one of them is this computer.
/// `sizes` are those the panel shows.
#[tauri::command]
pub fn transfer_files(
    connections: State<'_, Connections>,
    chosen: Chosen,
    sizes: Vec<Option<u64>>,
    to: Disk,
    folder: String,
) -> Result<(), FileError> {
    let (request, direction) = match (chosen.disk, to) {
        (Disk::Local, Disk::Remote { request }) => (request, Direction::Upload),
        (Disk::Remote { request }, Disk::Local) => (request, Direction::Download),
        _ => return Err(FileError::new(FileErrorKind::Unsupported, "")),
    };
    let sizes = sizes.into_iter().chain(std::iter::repeat(None));
    let wanted = chosen.names.into_iter().zip(sizes);
    let wanted = wanted.map(|(name, size)| Wanted {
        direction,
        from: chosen.folder.clone(),
        name,
        to: folder.clone(),
        size,
    });
    connections.transfer(request, wanted.collect())
}

/// Uploads the files dropped on the window.
#[tauri::command(async)]
pub fn transfer_dropped(
    connections: State<'_, Connections>,
    dropped: State<'_, Dropped>,
    request: RequestId,
    folder: String,
) -> Result<(), FileError> {
    connections.transfer(request, uploads(dropped.take(), &folder))
}

/// Asks for a folder and downloads files into it. False when the user
/// cancelled, also below.
#[tauri::command(async)]
pub fn download_to(
    window: tauri::WebviewWindow,
    connections: State<'_, Connections>,
    request: RequestId,
    folder: String,
    names: Vec<String>,
    sizes: Vec<Option<u64>>,
) -> Result<bool, FileError> {
    let dialog = window.dialog().file().set_parent(&window);
    let picked = dialog.blocking_pick_folder();
    let Some(to) = picked.and_then(|folder| folder.into_path().ok()) else {
        return Ok(false);
    };
    let to = from_os(to.as_os_str());
    let sizes = sizes.into_iter().chain(std::iter::repeat(None));
    let wanted = names.into_iter().zip(sizes);
    let wanted = wanted.map(|(name, size)| Wanted {
        direction: Direction::Download,
        from: folder.clone(),
        name,
        to: to.clone(),
        size,
    });
    connections.transfer(request, wanted.collect())?;
    Ok(true)
}

/// Asks for files, or for folders, and uploads them.
#[tauri::command(async)]
pub fn upload_from(
    window: tauri::WebviewWindow,
    connections: State<'_, Connections>,
    request: RequestId,
    folder: String,
    folders: bool,
) -> Result<bool, FileError> {
    let dialog = window.dialog().file().set_parent(&window);
    let picked = match folders {
        true => dialog.blocking_pick_folders(),
        false => dialog.blocking_pick_files(),
    };
    let Some(picked) = picked else {
        return Ok(false);
    };
    let paths = picked.into_iter().filter_map(|path| path.into_path().ok());
    connections.transfer(request, uploads(paths.collect(), &folder))?;
    Ok(true)
}

/// Everything about the queue but its lines. The same comes as an event
/// whenever it changes.
#[tauri::command]
pub fn transfers(connections: State<'_, Connections>) -> Summary {
    connections.transfers().summary()
}

#[tauri::command]
pub fn transfer_rows(
    connections: State<'_, Connections>,
    tab: Tab,
    from: usize,
    count: usize,
) -> Vec<Row> {
    connections.transfers().rows(tab, from, count)
}

/// Every line of a list, to select them all.
#[tauri::command]
pub fn transfer_ids(connections: State<'_, Connections>, tab: Tab) -> Vec<ItemId> {
    connections.transfers().all(tab)
}

#[tauri::command]
pub fn pause_transfers(connections: State<'_, Connections>, paused: bool) {
    connections.transfers().pause(paused);
}

/// What the user does with lines of the queue.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    Remove,
    Hold,
    Release,
    Retry,
    Move { to: Move },
}

#[tauri::command]
pub fn change_transfers(connections: State<'_, Connections>, ids: HashSet<ItemId>, change: Change) {
    let transfers = connections.transfers();
    match change {
        Change::Remove => transfers.remove(&ids),
        Change::Hold => transfers.hold(&ids, true),
        Change::Release => transfers.hold(&ids, false),
        Change::Retry => transfers.retry(&ids),
        Change::Move { to } => transfers.shift(&ids, to),
    }
}

/// Answers the question about a name that is taken.
#[tauri::command]
pub fn answer_transfer(
    connections: State<'_, Connections>,
    id: ItemId,
    decision: Decision,
    for_all: bool,
) {
    connections.transfers().answer(id, decision, for_all);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_files_go_by_folder_and_name() {
        let folder = std::path::absolute("some folder").unwrap();
        let dropped = Dropped::default();
        dropped.keep(vec![folder.join("a b.txt"), PathBuf::from("/")]);
        let wanted = uploads(dropped.take(), "/srv");
        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[0].from, from_os(folder.as_os_str()));
        assert_eq!((&*wanted[0].name, &*wanted[0].to), ("a b.txt", "/srv"));
        assert!(dropped.take().is_empty());
    }
}
