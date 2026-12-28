//! Commands for the saved servers and for connections to them. Sessions
//! live in `config.toml`, passwords in the system password store; a saved
//! password never goes to the web view.

use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sondalink_core::config::{self, AppConfig};
use sondalink_core::connect::{
    change_known_hosts, Answer, ConnectError, Connector, Context, Login, Typed,
};
use sondalink_core::edit::Editing;
use sondalink_core::secrets::{KeyringStore, Secret, SecretStore};
use sondalink_core::session::{self, Auth, Charset, Color, Problem, Protocol, Session, Tunnel};
use sondalink_core::transfer::Transfers;
use sondalink_core::worker::{Event, RequestId, Target, Worker};
use sondalink_ftp::Ftp;
use sondalink_ssh::Ssh;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::commands::{AppState, Settings};
use crate::tunnels::TunnelView;

/// Name of the Tauri event that carries the events of the worker.
const EVENT: &str = "worker";

/// Larger than any file of settings.
const LARGEST_IMPORT: u64 = 16 << 20;

/// Connects a session the way it says.
struct AnyProtocol;

#[async_trait]
impl Connector for AnyProtocol {
    async fn login(&self, context: &Context) -> Result<Login, ConnectError> {
        match context.session.protocol {
            Protocol::Ssh | Protocol::Sftp => Ssh.login(context).await,
            Protocol::Ftps | Protocol::FtpsImplicit | Protocol::Ftp => Ftp.login(context).await,
        }
    }
}

/// Connections, and the store their passwords are in.
pub struct Connections {
    // Dropped before the worker they work with.
    transfers: Transfers,
    editing: Editing,
    worker: Worker,
    secrets: Arc<dyn SecretStore>,
}

impl Connections {
    pub fn start(app: AppHandle) -> std::io::Result<Self> {
        let secrets: Arc<dyn SecretStore> = Arc::new(KeyringStore);
        let state = app.state::<AppState>();
        let known_hosts = state.paths().map(|paths| paths.known_hosts_file());
        let queue = state.paths().map(|paths| paths.queue_file());
        let edits = state.paths().map(|paths| paths.edits_folder());
        let config = state.config().clone();
        let handle = app.clone();
        let show = move |file: &std::path::Path| {
            let editor = handle.state::<AppState>().config().editor.clone();
            crate::editor::show(file, &editor)
        };
        let worker = Worker::start(
            Arc::new(AnyProtocol),
            secrets.clone(),
            known_hosts,
            move |event| {
                if let Event::PasswordSaved { session } = &event {
                    let state = app.state::<AppState>();
                    state.password_was_saved(session);
                    if let Some(connections) = app.try_state::<Connections>() {
                        connections.sync(&state);
                    }
                }
                if let Err(error) = app.emit(EVENT, event) {
                    tracing::error!("an event was lost: {error}");
                }
            },
        )?;
        let transfers = worker.transfers(queue, config.transfers)?;
        transfers.sync_sessions(&config.sessions);
        worker.sync_sessions(&config.sessions);
        let editing = worker.editing(edits, Box::new(show));
        let editing = editing.ok_or_else(|| std::io::Error::other("no worker"))?;
        Ok(Self {
            transfers,
            editing,
            worker,
            secrets,
        })
    }

    pub fn transfers(&self) -> &Transfers {
        &self.transfers
    }

    pub fn editing(&self) -> &Editing {
        &self.editing
    }

    /// The saved sessions changed, and the queue follows.
    pub fn sync(&self, state: &AppState) {
        let sessions = state.config().sessions.clone();
        self.transfers.sync_sessions(&sessions);
        self.worker.sync_sessions(&sessions);
    }

    pub fn secrets(&self) -> &dyn SecretStore {
        &*self.secrets
    }

    pub fn worker(&self) -> &Worker {
        &self.worker
    }
}

/// A session as the web view knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    /// Empty until it is saved.
    id: String,
    name: String,
    folder: String,
    color: Color,
    protocol: Protocol,
    host: String,
    port: u16,
    user: String,
    auth: Auth,
    key_file: String,
    save_password: bool,
    /// The id of the session of the jump host, empty for none.
    jump: String,
    charset: Charset,
    remote_folder: String,
    local_folder: String,
    command: String,
    bookmarks: Vec<String>,
    tunnels: Vec<TunnelView>,
}

impl From<&Session> for SessionView {
    fn from(session: &Session) -> Self {
        let session = session.clone();
        Self {
            id: session.id,
            name: session.name,
            folder: session.folder,
            color: session.color,
            protocol: session.protocol,
            host: session.host,
            port: session.port,
            user: session.user,
            auth: session.auth,
            key_file: session.key_file,
            save_password: session.save_password,
            jump: session.jump,
            charset: session.charset,
            remote_folder: session.remote_folder,
            local_folder: session.local_folder,
            command: session.command,
            bookmarks: session.bookmarks,
            tunnels: session.tunnels.into_iter().map(TunnelView::from).collect(),
        }
    }
}

impl From<SessionView> for Session {
    fn from(view: SessionView) -> Self {
        Self {
            id: view.id,
            name: view.name,
            folder: view.folder,
            color: view.color,
            protocol: view.protocol,
            host: view.host,
            port: view.port,
            user: view.user,
            auth: view.auth,
            key_file: view.key_file,
            save_password: view.save_password,
            jump: view.jump,
            charset: view.charset,
            remote_folder: view.remote_folder,
            local_folder: view.local_folder,
            command: view.command,
            bookmarks: view.bookmarks,
            tunnels: view.tunnels.into_iter().map(Tunnel::from).collect(),
        }
    }
}

pub fn views(config: &AppConfig) -> Vec<SessionView> {
    config.sessions.iter().map(SessionView::from).collect()
}

/// The session form: the port as typed, and a password if one was typed.
#[derive(Debug, Deserialize)]
pub struct SessionForm {
    session: SessionView,
    port: String,
    password: Secret,
}

/// Why a form was not accepted.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FormError {
    /// Text keys of the wrong fields.
    Invalid { problems: Vec<&'static str> },
    /// A translated message.
    Failed { message: String },
}

impl FormError {
    pub fn invalid(problems: Vec<Problem>) -> Self {
        Self::Invalid {
            problems: problems.into_iter().map(Problem::text_key).collect(),
        }
    }
}

fn checked(form: SessionForm) -> Result<(Session, Secret), FormError> {
    Session::from(form.session)
        .checked(&form.port)
        .map(|session| (session, form.password))
        .map_err(FormError::invalid)
}

#[derive(Debug, Serialize)]
pub struct Saved {
    sessions: Vec<SessionView>,
    /// The session is saved, but not its password: a translated message.
    warning: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Imported {
    added: usize,
    /// Commands of sessions that were left out.
    commands: usize,
    sessions: Vec<SessionView>,
    settings: Settings,
}

impl AppState {
    /// The store has a password of the session now.
    fn password_was_saved(&self, id: &str) {
        let changed = self.change_config(|config| {
            if let Some(session) = config.sessions.iter_mut().find(|s| s.id == id) {
                session.save_password = true;
            }
        });
        // The reason is in the log. The session asks again next time.
        let _ = changed;
    }

    fn save_session(
        &self,
        secrets: &dyn SecretStore,
        form: SessionForm,
    ) -> Result<Saved, FormError> {
        let (mut session, password) = checked(form)?;
        // Without a file for the session its password would be left behind.
        session.save_password &= self.can_save();
        let (before, sessions) = self
            .change_config(|config| {
                let before = config.session(&session.id).cloned();
                if before.is_none() {
                    session.id = session::new_id(&config.sessions);
                }
                config.put_session(session.clone());
                (before, views(config))
            })
            .map_err(|message| FormError::Failed { message })?;
        let had_password = before.as_ref().is_some_and(|b| b.save_password);
        // A password is no passphrase, nor the other way round.
        let other_kind = before.is_some_and(|b| b.auth != session.auth);
        let (key, result) = if session.save_password && !password.is_empty() {
            let saved = secrets.set(&session.id, &password);
            ("session.password_not_saved", saved)
        } else if had_password && (!session.save_password || other_kind) {
            let removed = secrets.delete(&session.id);
            ("session.password_not_removed", removed)
        } else {
            ("", Ok(()))
        };
        Ok(Saved {
            sessions,
            warning: result.err().map(|e| self.message(key, &e)),
        })
    }

    fn delete_session(&self, secrets: &dyn SecretStore, id: &str) -> Result<Saved, String> {
        let (removed, sessions) =
            self.change_config(|config| (config.remove_session(id), views(config)))?;
        let result = match removed {
            Some(session) if session.save_password => secrets.delete(id),
            _ => Ok(()),
        };
        Ok(Saved {
            sessions,
            warning: result
                .err()
                .map(|e| self.message("session.password_not_removed", &e)),
        })
    }

    /// The settings and sessions of the file `path`, added to those here.
    fn import(&self, path: &std::path::Path) -> Result<Imported, String> {
        let file = read_import(path).map_err(|error| {
            tracing::warn!("cannot import {}: {error}", path.display());
            self.message("session.import_failed", &error)
        })?;
        self.change_config(|config| {
            let config::Imported { added, commands } = config.import(file);
            Imported {
                added,
                commands,
                sessions: views(config),
                settings: Settings::of(config),
            }
        })
    }
}

fn read_import(path: &std::path::Path) -> Result<AppConfig, String> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(LARGEST_IMPORT).read_to_string(&mut text))
        .map_err(|e| e.to_string())?;
    AppConfig::from_toml(&text).map_err(|e| e.to_string())
}

/// The saved sessions.
#[tauri::command]
pub fn sessions(state: State<'_, AppState>) -> Vec<SessionView> {
    views(&state.config())
}

/// Saves the session to `config.toml` and its password to the password
/// store.
#[tauri::command(async)]
pub fn save_session(
    state: State<'_, AppState>,
    connections: State<'_, Connections>,
    form: SessionForm,
) -> Result<Saved, FormError> {
    let saved = state.save_session(&*connections.secrets, form)?;
    connections.sync(&state);
    Ok(saved)
}

/// Removes the session and its saved password.
#[tauri::command(async)]
pub fn delete_session(
    state: State<'_, AppState>,
    connections: State<'_, Connections>,
    id: String,
) -> Result<Saved, String> {
    let saved = state.delete_session(&*connections.secrets, &id)?;
    connections.sync(&state);
    Ok(saved)
}

/// Tests the session of a form that need not be saved. The answer comes as
/// the event `connected`.
#[tauri::command]
pub fn test_form(
    state: State<'_, AppState>,
    connections: State<'_, Connections>,
    request: RequestId,
    form: SessionForm,
) -> Result<(), FormError> {
    let (mut session, password) = checked(form)?;
    // Only a password saved for this kind of login is worth trying.
    session.save_password = state
        .config()
        .session(&session.id)
        .is_some_and(|saved| saved.save_password && saved.auth == session.auth);
    let target = Target {
        typed: Typed::new(&session, password),
        session,
        can_remember: false,
    };
    connections.worker.test(request, target);
    Ok(())
}

/// Tests a saved session; false if there is no such session any more.
#[tauri::command]
pub fn test_session(
    state: State<'_, AppState>,
    connections: State<'_, Connections>,
    request: RequestId,
    id: String,
) -> bool {
    let Some(session) = state.config().session(&id).cloned() else {
        return false;
    };
    let target = Target {
        session,
        typed: Typed::default(),
        can_remember: state.can_save(),
    };
    connections.worker.test(request, target);
    true
}

/// Answers a question of a connection, `None` to give up.
#[tauri::command]
pub fn answer(connections: State<'_, Connections>, id: u64, answer: Option<Answer>) {
    connections.worker.answer(id, answer);
}

/// Gives up a connection or closes a terminal.
#[tauri::command]
pub fn cancel(connections: State<'_, Connections>, request: RequestId) {
    connections.worker.cancel(request);
}

/// Forgets the trusted key of a server, so the next connection asks.
#[tauri::command(async)]
pub fn forget_host_key(state: State<'_, AppState>, host: String, port: u16) -> Result<(), String> {
    let Some(paths) = state.paths() else {
        return Ok(());
    };
    change_known_hosts(&paths.known_hosts_file(), |hosts| {
        hosts.forget(&host, port);
    })
    .map_err(|error| {
        tracing::error!("cannot forget a key: {error}");
        error.to_string()
    })
}

/// Asks for a private key file; `None` when the user cancelled.
#[tauri::command(async)]
pub fn pick_key_file(window: tauri::WebviewWindow) -> Option<String> {
    let mut dialog = window.dialog().file().set_parent(&window);
    if let Some(ssh) = std::env::home_dir().map(|home| home.join(".ssh")) {
        if ssh.is_dir() {
            dialog = dialog.set_directory(ssh);
        }
    }
    let file = dialog.blocking_pick_file()?;
    Some(file.into_path().ok()?.display().to_string())
}

/// Asks for a folder of this computer; `None` when the user cancelled.
#[tauri::command(async)]
pub fn pick_folder(window: tauri::WebviewWindow) -> Option<String> {
    let folder = window.dialog().file().set_parent(&window);
    let folder = folder.blocking_pick_folder()?;
    Some(folder.into_path().ok()?.display().to_string())
}

/// Writes settings and sessions to a file the user chooses, and returns its
/// path; `None` when the user cancelled.
#[tauri::command(async)]
pub fn export_config(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let dialog = window.dialog().file().set_parent(&window);
    let Some(path) = dialog
        .add_filter("TOML", &["toml"])
        .set_file_name("sondalink.toml")
        .blocking_save_file()
        .and_then(|file| file.into_path().ok())
    else {
        return Ok(None);
    };
    let config = state.config().clone();
    config.save(&path).map_err(|error| {
        tracing::warn!("cannot export: {error}");
        state.message("session.export_failed", &error.to_string())
    })?;
    Ok(Some(path.display().to_string()))
}

/// Adds the sessions of an exported file and takes its settings; `None`
/// when the user cancelled.
#[tauri::command(async)]
pub fn import_config(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    connections: State<'_, Connections>,
) -> Result<Option<Imported>, String> {
    let dialog = window.dialog().file().set_parent(&window);
    let Some(path) = dialog
        .add_filter("TOML", &["toml"])
        .blocking_pick_file()
        .and_then(|file| file.into_path().ok())
    else {
        return Ok(None);
    };
    let imported = state.import(&path)?;
    connections.sync(&state);
    connections.transfers.set(state.config().transfers);
    Ok(Some(imported))
}

#[cfg(test)]
mod tests {
    use sondalink_core::paths::AppPaths;
    use sondalink_core::secrets::MemoryStore;

    use super::*;

    fn form(id: &str, auth: Auth, save_password: bool, password: &str) -> SessionForm {
        let session = Session {
            id: id.into(),
            host: "example.com".into(),
            user: "me".into(),
            auth,
            key_file: "~/.ssh/id".into(),
            save_password,
            ..Session::default()
        };
        SessionForm {
            session: SessionView::from(&session),
            port: "22".into(),
            password: password.into(),
        }
    }

    struct Desk {
        state: AppState,
        store: MemoryStore,
        dir: tempfile::TempDir,
    }

    impl Desk {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            Self {
                state: AppState::load(Some(AppPaths::new(dir.path()))),
                store: MemoryStore::default(),
                dir,
            }
        }

        fn save(&self, form: SessionForm) -> SessionView {
            let saved = self.state.save_session(&self.store, form).unwrap();
            assert_eq!(saved.warning, None);
            saved.sessions.last().unwrap().clone()
        }

        fn password(&self, id: &str) -> Option<Secret> {
            self.store.get(id).unwrap()
        }
    }

    #[test]
    fn passwords_go_to_the_store_and_nowhere_else() {
        let desk = Desk::new();
        let session = desk.save(form("", Auth::Password, true, "hunter2"));
        assert_eq!(session.name, "me@example.com");
        assert_eq!(desk.password(&session.id), Some("hunter2".into()));
        for entry in std::fs::read_dir(desk.dir.path()).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            assert!(!text.contains("hunter2"), "{text}");
        }
        assert!(!format!("{:?}", form("", Auth::Password, true, "hunter2")).contains("hunter2"));

        // An empty field leaves the saved one.
        desk.save(form(&session.id, Auth::Password, true, ""));
        assert_eq!(desk.password(&session.id), Some("hunter2".into()));
        // A password is not kept as the passphrase of a key.
        desk.save(form(&session.id, Auth::Key, true, ""));
        assert_eq!(desk.password(&session.id), None);
        // Nor when it is not to be saved any more.
        desk.save(form(&session.id, Auth::Password, true, "a"));
        desk.save(form(&session.id, Auth::Password, false, "b"));
        assert_eq!(desk.password(&session.id), None);
    }

    #[test]
    fn a_deleted_session_takes_its_password_along() {
        let desk = Desk::new();
        let session = desk.save(form("", Auth::Password, true, "pw"));
        let left = desk.state.delete_session(&desk.store, &session.id).unwrap();
        assert!(left.sessions.is_empty());
        assert_eq!(desk.password(&session.id), None);
        let again = AppState::load(Some(AppPaths::new(desk.dir.path())));
        assert!(again.config().sessions.is_empty());
    }

    #[test]
    fn wrong_fields_are_named() {
        let desk = Desk::new();
        let mut wrong = form("", Auth::Password, false, "");
        wrong.port = "x".into();
        let error = desk.state.save_session(&desk.store, wrong).unwrap_err();
        assert_eq!(
            error,
            FormError::Invalid {
                problems: vec!["session.problem_port"]
            }
        );
        assert!(desk.state.config().sessions.is_empty());
    }

    #[test]
    fn a_session_that_is_not_saved_leaves_no_password() {
        let state = AppState::load(None);
        let store = MemoryStore::default();
        let saved = state
            .save_session(&store, form("", Auth::Password, true, "pw"))
            .unwrap();
        assert_eq!(store.get(&saved.sessions[0].id).unwrap(), None);
        assert!(!saved.sessions[0].save_password);
    }

    #[test]
    fn exported_files_can_be_imported() {
        let desk = Desk::new();
        desk.save(form("", Auth::Password, true, "pw"));
        let file = desk.dir.path().join("export.toml");
        desk.state.config().save(&file).unwrap();
        let other = Desk::new();
        assert_eq!(other.state.import(&file).unwrap().added, 1);
        assert_eq!(other.state.import(&file).unwrap().added, 0);
        std::fs::write(&file, "sessions = 3").unwrap();
        assert!(other.state.import(&file).is_err());
        assert_eq!(other.state.config().sessions.len(), 1);
    }
}
