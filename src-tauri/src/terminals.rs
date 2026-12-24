//! Commands for terminals: their output goes to the web view as bytes
//! through a channel, and what the user types comes back.

use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use sondalink_core::secrets::Secret;
use sondalink_core::session::Session;
use sondalink_core::terminal::{Input, Size};
use sondalink_core::worker::{OutputSink, RequestId, Target};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::commands::AppState;
use crate::sessions::{Connections, FormError, SessionView};

/// More than anyone copies on purpose.
const LARGEST_CLIPBOARD: usize = 16 << 20;

/// What a terminal connects to.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Place {
    /// A saved session.
    Saved { id: String },
    /// A server that is not saved, with a password if one was typed.
    Unsaved {
        session: SessionView,
        password: Secret,
    },
    /// The connection of another terminal.
    Beside { request: RequestId },
}

/// A server typed as an address.
#[derive(Debug, Serialize)]
pub struct Address {
    session: SessionView,
    /// The password that was in the address, back where it came from.
    password: String,
}

#[tauri::command]
pub fn read_address(address: Secret) -> Result<Address, FormError> {
    let (session, password) =
        Session::from_address(address.expose()).map_err(FormError::invalid)?;
    Ok(Address {
        session: SessionView::from(&session),
        password: password.expose().to_owned(),
    })
}

/// Opens a terminal. How it goes comes as events of the worker; the error
/// is a translated message.
#[tauri::command]
pub fn open_terminal(
    state: State<'_, AppState>,
    connections: State<'_, Connections>,
    request: RequestId,
    place: Place,
    size: Size,
    output: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let output: OutputSink = Box::new(move |data| {
        if let Err(error) = output.send(InvokeResponseBody::Raw(data)) {
            tracing::error!("output of a terminal was lost: {error}");
        }
    });
    let gone = || state.message("session.gone", "");
    let worker = connections.worker();
    match place {
        Place::Saved { id } => {
            let target = Target {
                session: state.config().session(&id).cloned().ok_or_else(gone)?,
                typed: None,
                can_remember: state.can_save(),
            };
            worker.open(request, target, size, output);
        }
        Place::Unsaved { session, password } => {
            let session = Session::from(session);
            let port = session.port.to_string();
            let target = Target {
                session: Session {
                    save_password: false,
                    ..session.checked(&port).map_err(|_| gone())?
                },
                typed: Some(password),
                can_remember: false,
            };
            worker.open(request, target, size, output);
        }
        Place::Beside { request: beside } => worker.open_beside(request, beside, size, output),
    }
    Ok(())
}

/// Sends what was typed. `binary` text has one byte in each character, as
/// some mouse reports do.
#[tauri::command]
pub fn terminal_input(
    connections: State<'_, Connections>,
    request: RequestId,
    data: String,
    binary: bool,
) {
    let data = if binary {
        // Characters of a "binary string" are bytes.
        data.chars().map(|c| c as u8).collect()
    } else {
        data.into_bytes()
    };
    connections.worker().input(request, Input::Data(data));
}

#[tauri::command]
pub fn terminal_resize(connections: State<'_, Connections>, request: RequestId, size: Size) {
    connections.worker().input(request, Input::Resize(size));
}

/// The web view has shown `bytes` of the output.
#[tauri::command]
pub fn terminal_shown(connections: State<'_, Connections>, request: RequestId, bytes: usize) {
    connections.worker().confirm(request, bytes);
}

/// The clipboard of the system. It stays open: on Linux a program gives
/// its text away for as long as it runs.
#[derive(Default)]
pub struct Clipboard(Mutex<Option<arboard::Clipboard>>);

impl Clipboard {
    fn with<T>(
        &self,
        work: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, arboard::Error> {
        let mut clipboard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let open = match clipboard.take() {
            Some(open) => open,
            None => arboard::Clipboard::new()?,
        };
        work(clipboard.insert(open))
    }
}

/// The text in the clipboard, empty if there is something else in it.
#[tauri::command(async)]
pub fn read_clipboard(clipboard: State<'_, Clipboard>) -> Result<String, String> {
    match clipboard.with(|c| c.get_text()) {
        Ok(text) if text.len() > LARGEST_CLIPBOARD => Ok(String::new()),
        Ok(text) => Ok(text),
        Err(arboard::Error::ContentNotAvailable) => Ok(String::new()),
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command(async)]
pub fn write_clipboard(clipboard: State<'_, Clipboard>, text: String) -> Result<(), String> {
    clipboard
        .with(|c| c.set_text(text))
        .map_err(|e| e.to_string())
}

/// Opens a link from a terminal in the browser. A server wrote it, so only
/// web pages are opened: other kinds of links start programs.
#[tauri::command(async)]
pub fn open_link(app: AppHandle, url: String) -> Result<(), String> {
    let Some(url) = web_page(&url) else {
        return Err(url);
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|error| error.to_string())
}

fn web_page(url: &str) -> Option<String> {
    let url = tauri::Url::parse(url).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then(|| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_are_opened() {
        assert_eq!(
            web_page("HTTPS://example.com/a?b=\"c d\"").as_deref(),
            Some("https://example.com/a?b=%22c%20d%22")
        );
        for url in [
            "file:///C:/Windows/System32/calc.exe",
            "ms-settings:",
            "javascript:alert(1)",
            "C:\\Windows\\notepad.exe",
            "\\\\server\\share",
            "http://",
            "",
        ] {
            assert_eq!(web_page(url), None, "{url}");
        }
    }

    #[test]
    fn wrong_addresses_name_the_problem() {
        let error = read_address("host".into()).unwrap_err();
        let problems = vec!["session.problem_user"];
        assert_eq!(error, FormError::Invalid { problems });
        let address = read_address("me:pw@host".into()).unwrap();
        assert_eq!(address.password, "pw");
    }
}
