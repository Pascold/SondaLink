//! SondaLink: the desktop application. Its user interface is a web view
//! (`ui/`); this crate is a thin layer whose commands call `sondalink_core`
//! and hand the answers to the web view.

mod commands;
mod editor;
mod edits;
mod files;
mod imports;
mod logging;
mod sessions;
mod terminals;
mod transfers;
mod trash;
mod tunnels;
mod updates;
mod window;

use std::sync::atomic::{AtomicBool, Ordering};

use sondalink_core::paths::AppPaths;
use tauri::webview::PageLoadEvent;
use tauri::{Emitter, Manager, State};

/// The window asked whether to close with open terminals or transfers.
#[derive(Default)]
struct CloseAsked(AtomicBool);

/// What ends with the window.
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
struct Open {
    terminals: usize,
    transfers: usize,
    tunnels: usize,
    /// Files with changes that were not sent.
    edits: usize,
}

/// The user keeps the window open after all.
#[tauri::command]
fn keep_open(asked: State<'_, CloseAsked>) {
    asked.0.store(false, Ordering::Relaxed);
}

/// Starts the application and blocks until it quits.
pub fn run() {
    let paths = AppPaths::detect();
    logging::start(paths.as_ref());
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::AppState::load(paths))
        .manage(terminals::Clipboard::default())
        .manage(CloseAsked::default())
        .manage(files::Jobs::default())
        .manage(imports::Imports::default())
        .manage(transfers::Dropped::default())
        .manage(updates::Updates::default())
        .setup(|app| {
            app.manage(sessions::Connections::start(app.handle().clone())?);
            // The web view shows the window once its theme is applied.
            let state = app.state::<commands::AppState>();
            if let (Some(main), Some(paths)) = (app.get_webview_window("main"), state.paths()) {
                window::restore(&main, paths);
            }
            updates::start(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::startup,
            commands::texts,
            commands::save_settings,
            commands::snippets,
            commands::save_snippets,
            commands::open_outside,
            logging::read_log,
            logging::log_error,
            sessions::sessions,
            sessions::save_session,
            sessions::delete_session,
            sessions::test_form,
            sessions::test_session,
            sessions::answer,
            sessions::cancel,
            sessions::forget_host_key,
            sessions::pick_key_file,
            sessions::pick_folder,
            sessions::export_config,
            sessions::import_config,
            imports::import_sources,
            imports::find_sessions,
            imports::take_sessions,
            imports::forget_found,
            terminals::read_address,
            terminals::open_terminal,
            terminals::terminal_input,
            terminals::terminal_resize,
            terminals::terminal_shown,
            terminals::read_clipboard,
            terminals::write_clipboard,
            terminals::open_link,
            files::open_files,
            files::list_files,
            files::create_file,
            files::rename_file,
            files::read_link,
            files::measure_files,
            files::delete_files,
            files::change_mode,
            files::stop_job,
            files::move_files,
            files::folder_in,
            transfers::transfer_files,
            transfers::transfer_dropped,
            transfers::download_to,
            transfers::upload_from,
            transfers::transfers,
            transfers::transfer_rows,
            transfers::transfer_ids,
            transfers::pause_transfers,
            transfers::change_transfers,
            transfers::answer_transfer,
            tunnels::save_tunnel,
            tunnels::delete_tunnel,
            tunnels::open_tunnel,
            edits::edit_file,
            edits::edits,
            edits::show_edit,
            edits::reveal_edit,
            edits::send_edit,
            edits::ask_edit,
            edits::close_edit,
            edits::pick_editor,
            edits::forget_editor,
            files::bookmarks,
            files::save_bookmarks,
            updates::newer_release,
            keep_open,
        ])
        .on_page_load(|webview, payload| {
            // A page that starts anew knows nothing of the terminals the
            // one before it had open.
            if let (PageLoadEvent::Started, Some(connections)) = (
                payload.event(),
                webview.try_state::<sessions::Connections>(),
            ) {
                connections.worker().cancel_all();
                // Transfers go on.
                connections.transfers().window_is_new();
                webview.state::<files::Jobs>().stop_all();
                webview.state::<imports::Imports>().forget();
            }
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
                window.state::<transfers::Dropped>().keep(paths.clone());
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let connections = window.try_state::<sessions::Connections>();
                let open = connections.as_ref().map_or(Open::default(), |c| Open {
                    terminals: c.worker().open_terminals(),
                    transfers: c.transfers().running(),
                    tunnels: c.worker().open_tunnels(),
                    edits: c.editing().unsent(),
                });
                // Asked once only: a web view that does not answer must not
                // keep the window open.
                let asked = window.state::<CloseAsked>();
                if open.terminals + open.transfers + open.tunnels + open.edits > 0
                    && !asked.0.swap(true, Ordering::Relaxed)
                    && window.emit("close-asked", open).is_ok()
                {
                    api.prevent_close();
                    return;
                }
                if let Some(paths) = window.state::<commands::AppState>().paths() {
                    window::save(window, paths);
                }
                if let Some(connections) = connections {
                    connections.transfers().finish();
                }
            }
        })
        .run(tauri::generate_context!());
    if let Err(error) = result {
        tracing::error!("SondaLink cannot start: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    /// The window, the file name and the core call the application the same.
    #[test]
    fn the_configuration_names_the_application() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["productName"], sondalink_core::APP_NAME);
        assert_eq!(
            config["app"]["windows"][0]["title"],
            sondalink_core::APP_NAME
        );
        assert_eq!(config["mainBinaryName"], env!("CARGO_PKG_NAME"));
        assert_eq!(config["identifier"], "io.github.pascold.sondalink");
    }
}
