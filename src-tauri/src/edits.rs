//! Commands for files of servers that are open in other programs, see
//! [`sondalink_core::edit`].

use sondalink_core::edit::{Choice, EditId, Edited};
use sondalink_core::files::{FileError, FileErrorKind};
use sondalink_core::worker::RequestId;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::commands::AppState;
use crate::sessions::Connections;

/// Opens a file of a server in its program. How it goes is in the list.
#[tauri::command]
pub fn edit_file(
    connections: State<'_, Connections>,
    request: RequestId,
    folder: String,
    name: String,
) -> Result<(), FileError> {
    let worker = connections.worker();
    let fs = worker.files(request).ok_or_else(FileError::closed)?;
    let (session, _) = worker.origin(request).ok_or_else(FileError::closed)?;
    connections.editing().open(&session, fs, &folder, &name)
}

/// The files that are open, also those of earlier runs.
#[tauri::command]
pub fn edits(connections: State<'_, Connections>) -> Vec<Edited> {
    connections.editing().list()
}

/// Shows the copy in its program again.
#[tauri::command]
pub fn show_edit(connections: State<'_, Connections>, id: EditId) {
    connections.editing().show(id);
}

/// Shows the copy in the file manager.
#[tauri::command(async)]
pub fn reveal_edit(
    app: AppHandle,
    connections: State<'_, Connections>,
    id: EditId,
) -> Result<(), FileError> {
    let Some(file) = connections.editing().file(id) else {
        return Ok(());
    };
    app.opener()
        .reveal_item_in_dir(file)
        .map_err(|error| FileError::new(FileErrorKind::Other, error))
}

#[tauri::command]
pub fn send_edit(
    connections: State<'_, Connections>,
    id: EditId,
    choice: Option<Choice>,
    always: bool,
) {
    connections.editing().send(id, choice, always);
}

/// Changes of the file are not sent by themselves any more.
#[tauri::command]
pub fn ask_edit(connections: State<'_, Connections>, id: EditId) {
    connections.editing().ask_again(id);
}

/// Ends it. False if there is something unsent that `discard` does not
/// give up.
#[tauri::command]
pub async fn close_edit(
    connections: State<'_, Connections>,
    id: EditId,
    discard: bool,
) -> Result<bool, FileError> {
    Ok(connections.editing().close(id, discard).await)
}

/// Asks for the program that opens text files, and saves it. The web view
/// never names one itself. Returns the one that is set then.
#[tauri::command(async)]
pub fn pick_editor(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let dialog = window.dialog().file().set_parent(&window);
    #[cfg(windows)]
    let dialog = dialog.add_filter("*.exe", &["exe"]);
    #[cfg(target_os = "macos")]
    let dialog = dialog
        .add_filter("*.app", &["app"])
        .set_directory("/Applications");
    let picked = dialog.blocking_pick_file();
    let picked = picked.and_then(|file| file.into_path().ok());
    let Some(editor) = picked.and_then(|path| path.to_str().map(str::to_owned)) else {
        return Ok(state.config().editor.clone());
    };
    set_editor(&state, editor)
}

/// Text files open in the editor of the system again.
#[tauri::command(async)]
pub fn forget_editor(state: State<'_, AppState>) -> Result<String, String> {
    set_editor(&state, String::new())
}

fn set_editor(state: &AppState, editor: String) -> Result<String, String> {
    state.change_config(|config| {
        config.editor.clone_from(&editor);
        editor
    })
}
