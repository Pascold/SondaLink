//! Saved servers.

use serde::{Deserialize, Serialize};

pub const SSH_PORT: u16 = 22;

/// How the server is logged in to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Auth {
    #[default]
    Password,
    /// A private key file, with a passphrase or without.
    Key,
    /// The keys of a running SSH agent (ssh-agent, the OpenSSH agent of
    /// Windows or Pageant).
    Agent,
    /// Whatever the server asks, such as one-time codes.
    Interactive,
}

impl Auth {
    /// Logging in this way takes a password or passphrase worth saving.
    pub fn has_secret(self) -> bool {
        matches!(self, Auth::Password | Auth::Key)
    }
}

/// A saved server. Its password is not here, see [`crate::secrets`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Stable identifier, also the key of the saved password.
    pub id: String,
    pub name: String,
    /// The folder of the side panel it is listed in, empty for none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: Auth,
    /// The private key, for [`Auth::Key`]; `~` is the home folder.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key_file: String,
    /// Keep the password or passphrase in the system password store.
    pub save_password: bool,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            folder: String::new(),
            host: String::new(),
            port: SSH_PORT,
            user: String::new(),
            auth: Auth::default(),
            key_file: String::new(),
            save_password: false,
        }
    }
}

/// A wrong field of the session form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Host,
    Port,
    User,
    KeyFile,
}

impl Problem {
    pub const ALL: [Problem; 4] = [Self::Host, Self::Port, Self::User, Self::KeyFile];

    /// The text that explains it.
    pub fn text_key(self) -> &'static str {
        match self {
            Problem::Host => "session.problem_host",
            Problem::Port => "session.problem_port",
            Problem::User => "session.problem_user",
            Problem::KeyFile => "session.problem_key_file",
        }
    }
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

/// The host as typed: without spaces around it and without the brackets of
/// an IPv6 address.
fn clean_host(host: &str) -> &str {
    let host = host.trim();
    host.strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host)
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 255
        && !has_control(host)
        && !host.contains(|c: char| c.is_whitespace() || "/\\@[]".contains(c))
}

impl Session {
    /// The session as it is saved: trimmed, with the port as typed and a
    /// name if none was given. Fails with every wrong field.
    pub fn checked(&self, port: &str) -> Result<Session, Vec<Problem>> {
        let mut problems = Vec::new();
        let mut session = Session {
            id: self.id.clone(),
            name: self.name.trim().to_owned(),
            folder: self.folder.trim().to_owned(),
            host: clean_host(&self.host).to_owned(),
            port: SSH_PORT,
            user: self.user.trim().to_owned(),
            auth: self.auth,
            key_file: String::new(),
            save_password: self.save_password && self.auth.has_secret(),
        };
        if !valid_host(&session.host) {
            problems.push(Problem::Host);
        }
        match port.trim().parse::<u16>() {
            Ok(port) if port > 0 => session.port = port,
            _ => problems.push(Problem::Port),
        }
        if session.user.is_empty() || has_control(&session.user) {
            problems.push(Problem::User);
        }
        if self.auth == Auth::Key {
            session.key_file = self.key_file.trim().to_owned();
            if session.key_file.is_empty() || has_control(&session.key_file) {
                problems.push(Problem::KeyFile);
            }
        }
        if session.name.is_empty() {
            session.name = format!("{}@{}", session.user, session.host);
        }
        if problems.is_empty() {
            Ok(session)
        } else {
            Err(problems)
        }
    }

    /// Everything but the id is the same.
    pub fn same_as(&self, other: &Session) -> bool {
        Session {
            id: other.id.clone(),
            ..self.clone()
        } == *other
    }
}

/// An id no session of `sessions` has.
pub fn new_id(sessions: &[Session]) -> String {
    let mut number = {
        let mut bytes = [0; 8];
        match getrandom::fill(&mut bytes) {
            Ok(()) => u64::from_le_bytes(bytes),
            // Ids need not be secret, only different.
            Err(_) => std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as u64),
        }
    };
    loop {
        let id = format!("{number:016x}");
        if sessions.iter().all(|s| s.id != id) {
            return id;
        }
        number = number.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        Session {
            id: "1".into(),
            host: " [::1] ".into(),
            user: " me ".into(),
            folder: " Work ".into(),
            key_file: "~/.ssh/id".into(),
            ..Session::default()
        }
    }

    #[test]
    fn sessions_are_tidied_up() {
        let checked = session().checked(" 2222 ").unwrap();
        assert_eq!((checked.host.as_str(), checked.port), ("::1", 2222));
        assert_eq!(checked.name, "me@::1");
        assert_eq!(checked.folder, "Work");
        // Only a login with a key has a key file.
        assert_eq!(checked.key_file, "");
    }

    #[test]
    fn every_wrong_field_is_named() {
        let empty = Session {
            auth: Auth::Key,
            ..Session::default()
        };
        for port in ["", "0", "65536", "-1", "ssh"] {
            assert_eq!(empty.checked(port).unwrap_err(), Problem::ALL);
        }
        for host in ["a b", "me@host", "host/x", "a\nb"] {
            let session = Session {
                host: host.into(),
                ..session()
            };
            assert_eq!(session.checked("22").unwrap_err(), [Problem::Host]);
        }
    }

    #[test]
    fn only_logins_with_a_secret_save_one() {
        let agent = Session {
            auth: Auth::Agent,
            save_password: true,
            ..session()
        };
        assert!(!agent.checked("22").unwrap().save_password);
    }

    #[test]
    fn ids_differ() {
        let first = Session {
            id: new_id(&[]),
            ..Session::default()
        };
        assert_eq!(first.id.len(), 16);
        assert_ne!(new_id(std::slice::from_ref(&first)), first.id);
    }
}
