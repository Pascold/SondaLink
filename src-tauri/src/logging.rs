//! The program log: where it goes, and showing it in the window.

use std::sync::Mutex;

use serde::Serialize;
use sondalink_core::log;
use sondalink_core::paths::AppPaths;
use tracing_subscriber::fmt::writer::MakeWriterExt;
use tracing_subscriber::EnvFilter;

use crate::commands::AppState;

/// Warnings, and what SondaLink itself does, unless `RUST_LOG` says
/// otherwise.
const DEFAULT_FILTER: &str =
    "warn,sondalink_core=info,sondalink_ssh=info,sondalink_ftp=info,sondalink_app=info";

/// The longest message taken from the web view, in characters.
const LONGEST_MESSAGE: usize = 4000;

/// Starts the log. The release build on Windows has no console, so the log
/// also goes to a file in the data folder, where a bug report can find it.
pub fn start(paths: Option<&AppPaths>) {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false);
    match paths.map(log::start) {
        Some(Ok(file)) => builder
            .with_writer(std::io::stderr.and(Mutex::new(file)))
            .init(),
        Some(Err(error)) => {
            builder.with_writer(std::io::stderr).init();
            tracing::warn!("cannot write the log file: {error}");
        }
        None => builder.with_writer(std::io::stderr).init(),
    }
    // A release build ends at a panic; the log then says why.
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("SondaLink stopped: {info}");
        default(info);
    }));
    tracing::info!(
        "{} {} on {} {}",
        sondalink_core::APP_NAME,
        sondalink_core::VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH
    );
}

#[derive(Debug, Serialize)]
pub struct LogReply {
    text: String,
    /// The file has more before this.
    cut: bool,
}

/// The end of the log of this run.
#[tauri::command(async)]
pub fn read_log(state: tauri::State<'_, AppState>) -> Result<LogReply, String> {
    let Some(paths) = state.paths() else {
        return Ok(LogReply {
            text: String::new(),
            cut: false,
        });
    };
    log::tail(&paths.log_file(), log::TAIL_BYTES)
        .map(|tail| LogReply {
            text: tail.text,
            cut: tail.cut,
        })
        .map_err(|error| error.to_string())
}

/// Keeps an error of the web view, which has no console in a release.
#[tauri::command(async)]
pub fn log_error(message: String) {
    tracing::error!("window: {}", one_line(&message));
}

/// The message without line breaks, so it cannot pass for other lines of
/// the log, and not longer than useful.
fn one_line(message: &str) -> String {
    message
        .chars()
        .take(LONGEST_MESSAGE)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_stays_one_line() {
        assert_eq!(one_line("a\r\nb\u{1b}[0m"), "a  b [0m");
        assert_eq!(one_line(&"ż".repeat(5000)).chars().count(), LONGEST_MESSAGE);
    }
}
