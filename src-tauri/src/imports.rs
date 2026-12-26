//! Commands that take over the sessions of other programs. What was found
//! stays on this side: the web view learns that there is a password, and
//! never which.

use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use sondalink_core::import::{
    Found, FoundSession, ImportError, Machine, Note, Place, Skipped, Source,
};
use sondalink_core::secrets::SecretStore;
use sondalink_core::session::{Auth, Protocol, Session};
use tauri::State;
use tauri_plugin_dialog::DialogExt;

use crate::commands::AppState;
use crate::sessions::{views, Connections, SessionView};

/// What was found last, until it is taken or the window with it is closed.
#[derive(Default)]
pub struct Imports(Mutex<(u64, Option<Found>)>);

impl Imports {
    fn lock(&self) -> MutexGuard<'_, (u64, Option<Found>)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, found: Found) -> u64 {
        let mut last = self.lock();
        *last = (last.0 + 1, Some(found));
        last.0
    }

    /// Forgets the passwords with the rest.
    pub fn forget(&self) {
        self.lock().1 = None;
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceView {
    source: Source,
    /// Where its sessions are on this computer, `None` if there are none.
    place: Option<String>,
    /// They can be read from a file as well.
    has_files: bool,
}

/// A found session as the web view knows it.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundView {
    id: String,
    name: String,
    folder: String,
    protocol: Protocol,
    host: String,
    port: u16,
    /// Empty if the user has to say it.
    user: String,
    auth: Auth,
    /// The id of its jump host, which comes along.
    jump: String,
    tunnels: usize,
    has_password: bool,
    /// There is a session for this login already.
    known: bool,
    notes: Vec<Note>,
}

#[derive(Debug, Serialize)]
pub struct Findings {
    number: u64,
    place: String,
    sessions: Vec<FoundView>,
    skipped: Vec<Skipped>,
}

#[derive(Debug, Serialize)]
pub struct Taken {
    sessions: Vec<SessionView>,
    added: usize,
    /// Those that were here already.
    known: usize,
    passwords: usize,
    /// The sessions are saved, but not every password: a translated
    /// message.
    warning: Option<String>,
}

impl AppState {
    fn describe(&self, found: &Found) -> Vec<FoundView> {
        let config = self.config();
        let sessions: Vec<Session> = found.sessions.iter().map(|f| f.session.clone()).collect();
        let view = |found: &FoundSession| {
            let known = config.has_login(&sessions, &found.session);
            let session = found.session.clone();
            FoundView {
                id: session.id,
                name: session.name,
                folder: session.folder,
                protocol: session.protocol,
                host: session.host,
                port: session.port,
                user: session.user,
                auth: session.auth,
                jump: session.jump,
                tunnels: session.tunnels.len(),
                has_password: !found.password.is_empty(),
                known,
                notes: found.notes.clone(),
            }
        };
        found.sessions.iter().map(view).collect()
    }

    /// Saves the sessions, and their passwords only if the user said so. A
    /// password that is saved already stays as it is.
    fn take(
        &self,
        secrets: &dyn SecretStore,
        chosen: Vec<FoundSession>,
        with_passwords: bool,
    ) -> Result<Taken, String> {
        let checked: Result<Vec<Session>, _> = chosen
            .iter()
            .map(|found| found.session.checked(&found.session.port.to_string()))
            .collect();
        let sessions = checked.map_err(|problems| {
            let problem = problems.first().map_or("", |problem| problem.text_key());
            self.message(problem, "")
        })?;
        let added = self.change_config(|config| config.add_sessions(&sessions))?;
        let mut saved = Vec::new();
        let mut warning = None;
        // Without a file for the sessions the passwords would be left
        // behind.
        if with_passwords && self.can_save() {
            for (found, added) in chosen.iter().zip(&added) {
                let has_one = self
                    .config()
                    .session(&added.id)
                    .is_none_or(|session| session.save_password || !session.auth.has_secret());
                if found.password.is_empty() || has_one || saved.contains(&added.id) {
                    continue;
                }
                match secrets.set(&added.id, &found.password) {
                    Ok(()) => saved.push(added.id.clone()),
                    Err(error) => {
                        // It would refuse, or ask about, every other one.
                        warning = Some(self.message("import.passwords_not_saved", &error));
                        break;
                    }
                }
            }
        }
        if !saved.is_empty() {
            let marked = self.change_config(|config| {
                for session in &mut config.sessions {
                    session.save_password |= saved.contains(&session.id);
                }
            });
            if let Err(message) = marked {
                for id in saved.drain(..) {
                    if let Err(error) = secrets.delete(&id) {
                        tracing::error!("a password is left behind: {error}");
                    }
                }
                warning = Some(message);
            }
        }
        Ok(Taken {
            sessions: views(&self.config()),
            added: added.iter().filter(|added| added.is_new).count(),
            known: added.iter().filter(|added| !added.is_new).count(),
            passwords: saved.len(),
            warning,
        })
    }
}

/// The programs sessions can be taken over from.
#[tauri::command(async)]
pub fn import_sources() -> Vec<SourceView> {
    let machine = Machine::this();
    let view = |source: Source| SourceView {
        source,
        place: source.usual_place(&machine).map(|place| place.shown()),
        has_files: source != Source::Putty,
    };
    Source::ALL.into_iter().map(view).collect()
}

/// Reads the sessions of another program: from its usual place, or from a
/// file the user chooses. `None` when the user cancelled.
#[tauri::command(async)]
pub fn find_sessions(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    imports: State<'_, Imports>,
    source: Source,
    pick: bool,
) -> Result<Option<Findings>, ImportError> {
    let machine = Machine::this();
    let place = if pick {
        let dialog = window.dialog().file().set_parent(&window);
        let dialog = match source {
            Source::FileZilla => dialog.add_filter("FileZilla", &["xml"]),
            Source::MobaXterm => dialog.add_filter("MobaXterm", &["mxtsessions", "ini"]),
            Source::Putty | Source::OpenSsh => dialog,
        };
        let file = dialog.blocking_pick_file();
        file.and_then(|file| file.into_path().ok()).map(Place::Path)
    } else {
        source.usual_place(&machine)
    };
    let Some(place) = place else {
        return Ok(None);
    };
    let found = source.read(&place, &machine).inspect_err(|error| {
        tracing::warn!("cannot import from {}: {}", place.shown(), error.details);
    })?;
    Ok(Some(Findings {
        place: place.shown(),
        sessions: state.describe(&found),
        skipped: found.skipped.clone(),
        number: imports.keep(found),
    }))
}

/// Saves the sessions with the ids `picked` and the jump hosts they need.
/// `user` is for those without one. The error is a translated message.
#[tauri::command(async)]
pub fn take_sessions(
    state: State<'_, AppState>,
    connections: State<'_, Connections>,
    imports: State<'_, Imports>,
    number: u64,
    picked: Vec<String>,
    user: String,
    passwords: bool,
) -> Result<Taken, String> {
    let chosen = match &*imports.lock() {
        (last, Some(found)) if *last == number => found.chosen(&picked, &user),
        _ => Vec::new(),
    };
    let taken = state.take(connections.secrets(), chosen, passwords)?;
    imports.forget();
    connections.sync(&state);
    Ok(taken)
}

/// The window with what was found is closed.
#[tauri::command]
pub fn forget_found(imports: State<'_, Imports>) {
    imports.forget();
}

#[cfg(test)]
mod tests {
    use sondalink_core::paths::AppPaths;
    use sondalink_core::secrets::{MemoryStore, Secret};

    use super::*;

    const SITES: &str = r#"<FileZilla3><Servers>
<Server><Host>a.example.com</Host><Protocol>4</Protocol><User>ala</User>
<Pass encoding="base64">aHVudGVyMg==</Pass><Logontype>1</Logontype><Name>A</Name></Server>
<Server><Host>b.example.com</Host><Protocol>1</Protocol><Logontype>2</Logontype></Server>
</Servers></FileZilla3>"#;

    struct Desk {
        state: AppState,
        store: MemoryStore,
        found: Found,
        dir: tempfile::TempDir,
    }

    impl Desk {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("sites.xml");
            std::fs::write(&file, SITES).unwrap();
            let found = Source::FileZilla.read(&Place::Path(file.clone()), &Machine::default());
            std::fs::remove_file(file).unwrap();
            Self {
                state: AppState::load(Some(AppPaths::new(dir.path()))),
                store: MemoryStore::default(),
                found: found.unwrap(),
                dir,
            }
        }

        fn take(&self, passwords: bool) -> Taken {
            let ids = self.found.sessions.iter().map(|f| f.session.id.clone());
            let chosen = self.found.chosen(&ids.collect::<Vec<_>>(), "me");
            self.state.take(&self.store, chosen, passwords).unwrap()
        }
    }

    #[test]
    fn passwords_come_only_when_asked_for_and_only_to_the_store() {
        let desk = Desk::new();
        let views = desk.state.describe(&desk.found);
        assert!(views[0].has_password && !views[0].known);
        assert_eq!(views[1].user, "");
        assert!(!serde_json::to_string(&views).unwrap().contains("hunter2"));

        let taken = desk.take(false);
        assert_eq!((taken.added, taken.known, taken.passwords), (2, 0, 0));
        let session = desk.state.config().sessions[0].clone();
        assert!(!session.save_password);
        assert_eq!(desk.store.get(&session.id).unwrap(), None);
        assert!(desk.state.describe(&desk.found)[0].known);

        // The same again adds nothing but the password.
        let taken = desk.take(true);
        assert_eq!((taken.added, taken.known, taken.passwords), (0, 2, 1));
        assert!(desk.state.config().sessions[0].save_password);
        let password = desk.store.get(&session.id).unwrap();
        assert_eq!(password, Some("hunter2".into()));
        for entry in std::fs::read_dir(desk.dir.path()).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            assert!(!text.contains("hunter2") && !text.contains("aHVudGVyMg"));
        }

        // A password that was changed here since stays.
        desk.store.set(&session.id, &"newer".into()).unwrap();
        assert_eq!(desk.take(true).passwords, 0);
        assert_eq!(desk.store.get(&session.id).unwrap(), Some("newer".into()));
    }

    #[test]
    fn a_store_that_refuses_leaves_the_sessions() {
        struct Broken;
        impl SecretStore for Broken {
            fn get(&self, _: &str) -> Result<Option<Secret>, String> {
                Err("locked".into())
            }
            fn set(&self, _: &str, _: &Secret) -> Result<(), String> {
                Err("locked".into())
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                Err("locked".into())
            }
        }
        let desk = Desk::new();
        let chosen = desk.found.chosen(&["found-0".into()], "");
        let taken = desk.state.take(&Broken, chosen, true).unwrap();
        assert_eq!((taken.added, taken.passwords), (1, 0));
        assert!(taken.warning.unwrap().contains("locked"));
        assert!(!desk.state.config().sessions[0].save_password);
    }

    #[test]
    fn a_missing_user_is_refused() {
        let desk = Desk::new();
        let chosen = desk.found.chosen(&["found-1".into()], " ");
        assert!(desk.state.take(&desk.store, chosen, false).is_err());
        assert!(desk.state.config().sessions.is_empty());
    }
}
