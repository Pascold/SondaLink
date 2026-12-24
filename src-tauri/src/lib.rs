//! SondaLink: the desktop application. Its user interface is a web view
//! (`ui/`); this crate is a thin layer whose commands call `sondalink_core`
//! and hand the answers to the web view.

mod commands;
mod logging;
mod window;

use sondalink_core::paths::AppPaths;
use tauri::Manager;

/// Starts the application and blocks until it quits.
pub fn run() {
    let paths = AppPaths::detect();
    logging::start(paths.as_ref());
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(commands::AppState::load(paths))
        .setup(|app| {
            // The web view shows the window once its theme is applied.
            let state = app.state::<commands::AppState>();
            if let (Some(main), Some(paths)) = (app.get_webview_window("main"), state.paths()) {
                window::restore(&main, paths);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::startup,
            commands::texts,
            commands::save_settings,
            commands::open_outside,
            logging::read_log,
            logging::log_error,
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                if let Some(paths) = window.state::<commands::AppState>().paths() {
                    window::save(window, paths);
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
