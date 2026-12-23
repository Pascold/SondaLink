//! SondaLink: the desktop application. Its user interface is a web view
//! (`ui/`); this crate is a thin layer whose commands call `sondalink_core`
//! and hand the answers to the web view.

use serde::Serialize;

/// What the web view shows about the application.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    name: &'static str,
    version: &'static str,
}

#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        name: sondalink_core::APP_NAME,
        version: sondalink_core::VERSION,
    }
}

/// Starts the application and blocks until it quits.
pub fn run() {
    let result = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![app_info])
        .run(tauri::generate_context!());
    if let Err(error) = result {
        eprintln!("SondaLink cannot start: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window, the file name and the core call the application the same.
    #[test]
    fn the_configuration_names_the_application() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let info = app_info();
        assert_eq!(config["productName"], info.name);
        assert_eq!(config["app"]["windows"][0]["title"], info.name);
        assert_eq!(config["mainBinaryName"], env!("CARGO_PKG_NAME"));
        assert_eq!(config["identifier"], "io.github.pascold.sondalink");
    }
}
