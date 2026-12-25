//! Commands for the tunnels saved in sessions. An open one is a request of
//! the worker like any other: its events tell how it goes, and `cancel`
//! closes it.

use serde::{Deserialize, Serialize};
use sondalink_core::connect::Typed;
use sondalink_core::session::{new_id, Problem, Session, Tunnel, TunnelKind};
use sondalink_core::worker::{RequestId, Target};
use tauri::State;

use crate::commands::AppState;
use crate::sessions::{views, Connections, FormError, SessionView};

/// A tunnel as the web view knows it, see [`Tunnel`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelView {
    /// Empty until it is saved.
    id: String,
    name: String,
    kind: TunnelKind,
    listen: String,
    port: u16,
    host: String,
    host_port: u16,
}

impl From<Tunnel> for TunnelView {
    fn from(tunnel: Tunnel) -> Self {
        Self {
            id: tunnel.id,
            name: tunnel.name,
            kind: tunnel.kind,
            listen: tunnel.listen,
            port: tunnel.port,
            host: tunnel.host,
            host_port: tunnel.host_port,
        }
    }
}

impl From<TunnelView> for Tunnel {
    fn from(view: TunnelView) -> Self {
        Self {
            id: view.id,
            name: view.name,
            kind: view.kind,
            listen: view.listen,
            port: view.port,
            host: view.host,
            host_port: view.host_port,
        }
    }
}

/// The form of a tunnel: its ports as typed.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelForm {
    tunnel: TunnelView,
    port: String,
    host_port: String,
}

impl AppState {
    /// Changes the session `id`; a translated message if it is gone.
    fn change_session(
        &self,
        id: &str,
        change: impl FnOnce(&mut Session),
    ) -> Result<Vec<SessionView>, String> {
        let known = self.config().session(id).is_some();
        if !known {
            return Err(self.message("session.gone", ""));
        }
        self.change_config(|config| {
            if let Some(session) = config.sessions.iter_mut().find(|s| s.id == id) {
                change(session);
            }
            views(config)
        })
    }

    fn save_tunnel(&self, session: &str, form: TunnelForm) -> Result<Vec<SessionView>, FormError> {
        let tunnel = Tunnel::from(form.tunnel);
        let mut tunnel = tunnel
            .checked(&form.port, &form.host_port)
            .map_err(FormError::invalid)?;
        self.change_session(session, |session| {
            let known = session.tunnels.iter_mut().find(|t| t.id == tunnel.id);
            match known.filter(|_| !tunnel.id.is_empty()) {
                Some(known) => *known = tunnel,
                None => {
                    tunnel.id = new_id(&[]);
                    session.tunnels.push(tunnel);
                }
            }
        })
        .map_err(|message| FormError::Failed { message })
    }
}

/// Saves a tunnel in the session `session`; one without an id is new.
#[tauri::command(async)]
pub fn save_tunnel(
    state: State<'_, AppState>,
    session: String,
    form: TunnelForm,
) -> Result<Vec<SessionView>, FormError> {
    state.save_tunnel(&session, form)
}

#[tauri::command(async)]
pub fn delete_tunnel(
    state: State<'_, AppState>,
    session: String,
    id: String,
) -> Result<Vec<SessionView>, String> {
    state.change_session(&session, |session| session.tunnels.retain(|t| t.id != id))
}

/// Opens a saved tunnel. The error is a translated message.
#[tauri::command]
pub fn open_tunnel(
    state: State<'_, AppState>,
    connections: State<'_, Connections>,
    request: RequestId,
    session: String,
    id: String,
) -> Result<(), String> {
    let gone = || state.message("session.gone", "");
    let session = state.config().session(&session).cloned().ok_or_else(gone)?;
    let tunnel = session.tunnels.iter().find(|tunnel| tunnel.id == id);
    let tunnel = tunnel.ok_or_else(gone)?;
    // The file can be written by hand.
    let checked = tunnel.checked(&tunnel.port.to_string(), &tunnel.host_port.to_string());
    let tunnel = checked.map_err(|problems| {
        let problem = problems.first().copied().unwrap_or(Problem::Port);
        state.message(problem.text_key(), "")
    })?;
    let target = Target {
        session,
        typed: Typed::default(),
        can_remember: state.can_save(),
    };
    connections.worker().open_tunnel(request, target, tunnel);
    Ok(())
}

#[cfg(test)]
mod tests {
    use sondalink_core::paths::AppPaths;

    use super::*;

    fn form(id: &str, port: &str) -> TunnelForm {
        TunnelForm {
            tunnel: TunnelView::from(Tunnel {
                id: id.into(),
                host: "db".into(),
                ..Tunnel::default()
            }),
            port: port.into(),
            host_port: "5432".into(),
        }
    }

    #[test]
    fn tunnels_are_saved_in_their_session() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::load(Some(AppPaths::new(dir.path())));
        let session = Session {
            id: "s".into(),
            ..Session::default()
        };
        state
            .change_config(|config| config.put_session(session))
            .unwrap();
        state.save_tunnel("s", form("", "15432")).unwrap();
        let id = state.config().sessions[0].tunnels[0].id.clone();
        state.save_tunnel("s", form(&id, "15433")).unwrap();
        state.save_tunnel("s", form("", "15434")).unwrap();
        let again = AppState::load(Some(AppPaths::new(dir.path())));
        let tunnels = again.config().sessions[0].tunnels.clone();
        let ports: Vec<u16> = tunnels.iter().map(|tunnel| tunnel.port).collect();
        assert_eq!(ports, [15433, 15434]);
        // Only this computer gets in, unless the user says otherwise.
        assert!(tunnels.iter().all(|t| t.listen == "127.0.0.1"));

        let problems = vec!["session.problem_port"];
        let error = state.save_tunnel("s", form("", "x")).unwrap_err();
        assert_eq!(error, FormError::Invalid { problems });
        assert!(state.save_tunnel("gone", form("", "1")).is_err());
    }
}
