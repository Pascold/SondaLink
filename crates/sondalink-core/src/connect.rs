//! Connecting to a server: what a protocol needs from the rest of the
//! program (saved passwords, trusted keys, questions to the user) and how
//! it says what went wrong.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::known_hosts::{HostKey, KnownHosts};
use crate::secrets::{Secret, SecretStore};
use crate::session::Session;
use crate::terminal::Link;

/// Something only the user can answer while a connection is made. Texts
/// that come from the server went through [`clean`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Question {
    /// A server that was never connected to shows this key.
    HostKey {
        host: String,
        port: u16,
        key: HostKey,
    },
    /// A certificate that does not prove that it is this server.
    Certificate {
        host: String,
        port: u16,
        key: HostKey,
        /// The text that says what is wrong with it.
        reason: &'static str,
        detail: String,
        /// The user trusted another one before.
        changed: bool,
    },
    #[serde(rename_all = "camelCase")]
    Password {
        user: String,
        host: String,
        /// Nothing hides the password on its way to the server.
        plain: bool,
        /// The one before was refused.
        again: bool,
        can_remember: bool,
        /// The session is set to save it.
        remember: bool,
    },
    #[serde(rename_all = "camelCase")]
    Passphrase {
        file: String,
        again: bool,
        can_remember: bool,
        /// The session is set to save it.
        remember: bool,
    },
    /// Questions of the server, such as a one-time code.
    Interactive {
        host: String,
        name: String,
        instructions: String,
        prompts: Vec<Prompt>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Prompt {
    pub text: String,
    /// The answer may be shown while it is typed.
    pub echo: bool,
}

/// The answer to a [`Question`]; no answer means the user gave up.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// One for each field; none for a host key or a certificate, which is
    /// trusted then.
    #[serde(default)]
    pub values: Vec<Secret>,
    /// Save the password or passphrase if it is the right one.
    #[serde(default)]
    pub remember: bool,
}

/// Text of a server as it can be shown: one or more lines without control
/// and direction characters, which could disguise it, and not endless.
pub fn clean(text: &str) -> String {
    const LONGEST: usize = 2000;
    text.chars()
        .filter(|&c| {
            c == '\n'
                || !(c.is_control()
                    || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
        })
        .take(LONGEST)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    /// The user gave up.
    Cancelled,
    /// The name of the host has no address.
    HostNotFound,
    ConnectionRefused,
    TimedOut,
    Unreachable,
    /// Something else than an SSH server answers.
    NotSsh,
    /// Something else than an FTP server answers.
    NotFtp,
    /// The FTP server does not encrypt.
    NoTls,
    /// The FTP server lets nobody in without encryption.
    NeedsTls,
    /// The encryption could not be agreed on.
    Tls,
    /// The server takes no more connections now.
    TooMany,
    NoCommonAlgorithm,
    /// The server closed the connection.
    Closed,
    /// Another key than the trusted one: someone may be in between.
    HostKeyChanged {
        known: Box<HostKey>,
        shown: HostKey,
    },
    KnownHosts,
    LoginRefused,
    /// The server has no login of the chosen kind.
    MethodUnavailable {
        offered: String,
    },
    KeyFileMissing {
        file: String,
    },
    KeyFileInvalid {
        file: String,
    },
    /// The public half was chosen instead of the private key.
    KeyFilePublic {
        file: String,
    },
    WrongPassphrase {
        file: String,
    },
    AgentMissing,
    AgentEmpty,
    PasswordStore,
    /// The session of the jump host is gone, or is none of SSH.
    JumpMissing,
    /// Jump hosts that lead through each other.
    JumpLoop,
    /// The jump host does not get to the server, or does not try.
    JumpRefused,
    /// Another program has the port a tunnel wants.
    PortTaken,
    /// The system keeps the port for administrators.
    PortDenied,
    /// The address a tunnel wants to listen on is none of this computer.
    ListenAddress,
    /// The server does not let a tunnel listen there.
    ListenRefused,
    /// The server does not get to where a tunnel leads.
    DialRefused,
    /// The protocol has no tunnels.
    NoTunnels,
    /// The login worked, but the server gives no shell.
    NoShell,
    /// The login worked, but the server gives no files.
    NoFiles,
    Other,
}

impl ErrorKind {
    /// The text that says what happened and what to do.
    pub fn text_key(&self) -> &'static str {
        match self {
            Self::Cancelled => "connect.error_cancelled",
            Self::HostNotFound => "connect.error_host_not_found",
            Self::ConnectionRefused => "connect.error_connection_refused",
            Self::TimedOut => "connect.error_timed_out",
            Self::Unreachable => "connect.error_unreachable",
            Self::NotSsh => "connect.error_not_ssh",
            Self::NotFtp => "connect.error_not_ftp",
            Self::NoTls => "connect.error_no_tls",
            Self::NeedsTls => "connect.error_needs_tls",
            Self::Tls => "connect.error_tls",
            Self::TooMany => "connect.error_too_many",
            Self::NoCommonAlgorithm => "connect.error_no_common_algorithm",
            Self::Closed => "connect.error_closed",
            Self::HostKeyChanged { .. } => "connect.error_host_key_changed",
            Self::KnownHosts => "connect.error_known_hosts",
            Self::LoginRefused => "connect.error_login_refused",
            Self::MethodUnavailable { .. } => "connect.error_method_unavailable",
            Self::KeyFileMissing { .. } => "connect.error_key_file_missing",
            Self::KeyFileInvalid { .. } => "connect.error_key_file_invalid",
            Self::KeyFilePublic { .. } => "connect.error_key_file_public",
            Self::WrongPassphrase { .. } => "connect.error_wrong_passphrase",
            Self::AgentMissing => "connect.error_agent_missing",
            Self::AgentEmpty => "connect.error_agent_empty",
            Self::PasswordStore => "connect.error_password_store",
            Self::JumpMissing => "connect.error_jump_missing",
            Self::JumpLoop => "connect.error_jump_loop",
            Self::JumpRefused => "connect.error_jump_refused",
            Self::PortTaken => "connect.error_port_taken",
            Self::PortDenied => "connect.error_port_denied",
            Self::ListenAddress => "connect.error_listen_address",
            Self::ListenRefused => "connect.error_listen_refused",
            Self::DialRefused => "connect.error_dial_refused",
            Self::NoTunnels => "connect.error_no_tunnels",
            Self::NoShell => "connect.error_no_shell",
            Self::NoFiles => "connect.error_no_files",
            Self::Other => "connect.error_other",
        }
    }
}

/// A server on the way to another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JumpHost {
    /// The name of its session.
    pub name: String,
    pub host: String,
    pub port: u16,
}

impl From<&Session> for JumpHost {
    fn from(session: &Session) -> Self {
        Self {
            name: session.name.clone(),
            host: session.host.clone(),
            port: session.port,
        }
    }
}

/// Why there is no connection: a text for the user, and the raw message
/// for its details.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}: {detail}", kind.text_key())]
pub struct ConnectError {
    pub kind: ErrorKind,
    pub detail: String,
    /// It happened there and not at the server itself.
    pub jump: Option<Box<JumpHost>>,
}

impl ConnectError {
    pub fn new(kind: ErrorKind, detail: impl ToString) -> Self {
        Self {
            kind,
            detail: clean(&detail.to_string()),
            jump: None,
        }
    }

    pub fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "")
    }

    /// The placeholders of the text.
    fn args(&self) -> BTreeMap<&'static str, &str> {
        match &self.kind {
            ErrorKind::MethodUnavailable { offered } => BTreeMap::from([("offered", &**offered)]),
            ErrorKind::KeyFileMissing { file }
            | ErrorKind::KeyFileInvalid { file }
            | ErrorKind::KeyFilePublic { file }
            | ErrorKind::WrongPassphrase { file } => BTreeMap::from([("file", &**file)]),
            _ => BTreeMap::new(),
        }
    }
}

/// As the web view gets it: the key of a text and its placeholders.
impl Serialize for ConnectError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Changed<'a> {
            known: &'a HostKey,
            shown: &'a HostKey,
        }
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Reply<'a> {
            key: &'static str,
            args: BTreeMap<&'static str, &'a str>,
            detail: &'a str,
            cancelled: bool,
            changed_key: Option<Changed<'a>>,
            jump: Option<&'a JumpHost>,
        }
        Reply {
            key: self.kind.text_key(),
            args: self.args(),
            detail: &self.detail,
            cancelled: self.kind == ErrorKind::Cancelled,
            changed_key: match &self.kind {
                ErrorKind::HostKeyChanged { known, shown } => Some(Changed { known, shown }),
                _ => None,
            },
            jump: self.jump.as_deref(),
        }
        .serialize(serializer)
    }
}

/// What a connection told about the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    /// The name the server gives its software, such as `OpenSSH_9.9`.
    pub software: String,
    /// The key or certificate that proved who it is; none without
    /// encryption.
    pub host_key: Option<HostKey>,
}

/// Passwords the user typed while the program runs. More connections to
/// the same servers need them. Each belongs to one login: a session that
/// leads somewhere else now does not get it.
#[derive(Debug, Clone, Default)]
pub struct Typed(BTreeMap<LoginOf, Secret>);

/// The id, user, host and port of a session.
type LoginOf = (String, String, String, u16);

fn login_of(session: &Session) -> LoginOf {
    (
        session.id.clone(),
        session.user.clone(),
        session.host.clone(),
        session.port,
    )
}

impl Typed {
    /// The password of `session`, if it is not empty.
    pub fn new(session: &Session, secret: Secret) -> Self {
        let mut typed = Self::default();
        typed.set(session, Some(secret));
        typed
    }

    pub fn set(&mut self, session: &Session, secret: Option<Secret>) {
        let login = login_of(session);
        match secret.filter(|secret| !secret.is_empty()) {
            Some(secret) => self.0.insert(login, secret),
            None => self.0.remove(&login),
        };
    }

    pub fn get(&self, session: &Session) -> Option<&Secret> {
        self.0.get(&login_of(session))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// How far a connection got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Connecting,
    LoggingIn,
}

/// The user, as a protocol sees them.
#[async_trait]
pub trait User: Send + Sync {
    /// The answer, `None` when the user gave up.
    async fn ask(&self, question: Question) -> Option<Answer>;
    fn step(&self, step: Step);
    /// The password store has a password they typed.
    fn password_saved(&self) {}
}

/// Everything a protocol needs to connect one session.
pub struct Context {
    pub session: Session,
    /// The server to go through; it may have one of its own.
    pub jump: Option<Box<Context>>,
    /// A password typed in just now, used before the saved one.
    pub typed: Option<Secret>,
    /// Passwords the user types may be saved for the session.
    pub can_remember: bool,
    pub user: Arc<dyn User>,
    pub secrets: Arc<dyn SecretStore>,
    /// `known_hosts.toml`; `None` when nothing is saved.
    pub known_hosts: Option<PathBuf>,
    /// The connection is for transfers: speed matters more than memory.
    pub bulk: bool,
}

/// Runs `work` where it may block.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ConnectError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| ConnectError::new(ErrorKind::Other, e))
}

/// Changes to the file run one after another, so none is lost.
static KNOWN_HOSTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Reads `known_hosts.toml`, changes it and saves it.
pub fn change_known_hosts(
    path: &std::path::Path,
    change: impl FnOnce(&mut KnownHosts),
) -> Result<(), crate::config::ConfigError> {
    let _guard = KNOWN_HOSTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut hosts = KnownHosts::load(path)?;
    change(&mut hosts);
    hosts.save(path)
}

impl Context {
    /// Asks the user, or fails with [`ErrorKind::Cancelled`].
    pub async fn ask(&self, question: Question) -> Result<Answer, ConnectError> {
        self.user
            .ask(question)
            .await
            .ok_or_else(ConnectError::cancelled)
    }

    /// The password or passphrase to try first: the one typed in, or the
    /// saved one.
    pub async fn first_secret(&self) -> Result<Option<Secret>, ConnectError> {
        if let Some(typed) = self.typed.as_ref().filter(|s| !s.is_empty()) {
            return Ok(Some(typed.clone()));
        }
        if !(self.session.save_password && self.session.auth.has_secret()) {
            return Ok(None);
        }
        let (secrets, id) = (self.secrets.clone(), self.session.id.clone());
        blocking(move || secrets.get(&id))
            .await?
            .map_err(|e| ConnectError::new(ErrorKind::PasswordStore, e))
    }

    /// Saves a password that was right. The connection stands either way,
    /// so a failure only goes to the log.
    pub async fn remember(&self, secret: Secret) -> bool {
        if !self.can_remember {
            return false;
        }
        let (secrets, id) = (self.secrets.clone(), self.session.id.clone());
        let saved = blocking(move || secrets.set(&id, &secret)).await;
        match saved {
            Ok(Ok(())) => {
                self.user.password_saved();
                true
            }
            Ok(Err(error)) => {
                tracing::error!("cannot save the password: {error}");
                false
            }
            Err(error) => {
                tracing::error!("cannot save the password: {error}");
                false
            }
        }
    }

    /// The trusted key of the server.
    pub async fn known_key(&self) -> Result<Option<HostKey>, ConnectError> {
        let Some(path) = self.known_hosts.clone() else {
            return Ok(None);
        };
        let (host, port) = (self.session.host.clone(), self.session.port);
        blocking(move || KnownHosts::load(&path).map(|hosts| hosts.key(&host, port).cloned()))
            .await?
            .map_err(|e| ConnectError::new(ErrorKind::KnownHosts, e))
    }

    /// Trusts the key of the server from now on.
    pub async fn trust(&self, key: HostKey) -> Result<(), ConnectError> {
        let Some(path) = self.known_hosts.clone() else {
            return Ok(());
        };
        let (host, port) = (self.session.host.clone(), self.session.port);
        blocking(move || change_known_hosts(&path, |hosts| hosts.trust(&host, port, key)))
            .await?
            .map_err(|e| ConnectError::new(ErrorKind::KnownHosts, e))
    }
}

/// What came of a login.
pub struct Login {
    pub link: Box<dyn Link>,
    /// A password was saved in the password store.
    pub remembered: bool,
}

/// A protocol, as the worker sees it.
#[async_trait]
pub trait Connector: Send + Sync {
    /// Connects and logs in.
    async fn login(&self, context: &Context) -> Result<Login, ConnectError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Language;

    #[test]
    fn server_texts_are_cleaned() {
        assert_eq!(clean(" a\x1b[31m\u{202e}b\r\nc\0 "), "a[31mb\nc");
        assert_eq!(clean(&"x".repeat(9000)).len(), 2000);
    }

    #[test]
    fn every_error_has_a_text_with_its_placeholders() {
        let file = String::from("f");
        let key = HostKey {
            algorithm: "a".into(),
            fingerprint: "b".into(),
        };
        let kinds = [
            ErrorKind::Cancelled,
            ErrorKind::HostNotFound,
            ErrorKind::ConnectionRefused,
            ErrorKind::TimedOut,
            ErrorKind::Unreachable,
            ErrorKind::NotSsh,
            ErrorKind::NotFtp,
            ErrorKind::NoTls,
            ErrorKind::NeedsTls,
            ErrorKind::Tls,
            ErrorKind::TooMany,
            ErrorKind::NoCommonAlgorithm,
            ErrorKind::Closed,
            ErrorKind::HostKeyChanged {
                known: Box::new(key.clone()),
                shown: key,
            },
            ErrorKind::KnownHosts,
            ErrorKind::LoginRefused,
            ErrorKind::MethodUnavailable {
                offered: "x".into(),
            },
            ErrorKind::KeyFileMissing { file: file.clone() },
            ErrorKind::KeyFileInvalid { file: file.clone() },
            ErrorKind::KeyFilePublic { file: file.clone() },
            ErrorKind::WrongPassphrase { file },
            ErrorKind::AgentMissing,
            ErrorKind::AgentEmpty,
            ErrorKind::PasswordStore,
            ErrorKind::Other,
        ];
        for kind in kinds {
            let error = ConnectError::new(kind, "");
            let args: Vec<(&str, &str)> = error.args().into_iter().collect();
            for language in [Language::En, Language::Pl] {
                let key = error.kind.text_key();
                let text = crate::i18n::text(language, key, &args);
                assert_ne!(text, key);
                assert!(!text.contains('{'), "{text}");
            }
        }
        for problem in crate::session::Problem::ALL {
            let key = problem.text_key();
            assert_ne!(crate::i18n::text(Language::En, key, &[]), key);
        }
    }
}
