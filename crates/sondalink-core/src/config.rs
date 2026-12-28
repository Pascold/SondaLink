//! User settings: model, defaults and persistence.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::session::{self, Session};

/// Current schema version of `config.toml`.
pub const CONFIG_VERSION: u32 = 1;

const FILE_HEADER: &str = "\
# SondaLink configuration.
# Passwords are never stored here; they live in the system password store.

";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("invalid configuration file: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("cannot serialize configuration: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error(
        "configuration version {0} is newer than this SondaLink supports ({CONFIG_VERSION}); \
         please update SondaLink"
    )]
    TooNew(i64),
}

/// UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    En,
    Pl,
}

impl Language {
    /// Language matching a BCP 47 locale such as `pl-PL`, English otherwise.
    pub fn from_locale(locale: &str) -> Language {
        let language = locale.split(['-', '_', '.']).next().unwrap_or_default();
        if language.eq_ignore_ascii_case("pl") {
            Language::Pl
        } else {
            Language::En
        }
    }
}

/// UI colour theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Dark,
    Light,
    /// Follow the operating system.
    #[default]
    System,
}

/// Colours of the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    /// Dark or light, as the window.
    #[default]
    Auto,
    Dark,
    Light,
    Contrast,
    Warm,
}

/// How terminals look and behave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalConfig {
    /// Name of a font on this computer, empty for the usual one.
    pub font: String,
    /// In pixels.
    pub font_size: u32,
    pub scheme: Scheme,
    /// Lines kept above the screen.
    pub scrollback: u32,
    /// Programs on the server may write to the clipboard (OSC 52).
    pub server_clipboard: bool,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            font: String::new(),
            font_size: 14,
            scheme: Scheme::default(),
            scrollback: 10_000,
            server_clipboard: false,
        }
    }
}

impl TerminalConfig {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The settings with every value in its limits.
    pub fn sane(self) -> Self {
        let font = self.font.trim();
        let odd = |c: char| c.is_control() || "\"\\;{}<>".contains(c);
        Self {
            font: match font.chars().count() <= 100 && !font.contains(odd) {
                true => font.to_owned(),
                false => String::new(),
            },
            font_size: self.font_size.clamp(8, 40),
            scrollback: self.scrollback.min(100_000),
            ..self
        }
    }
}

/// How files are transferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferConfig {
    /// Connections used at the same time.
    pub connections: u32,
    /// The most KiB in a second, 0 for no limit.
    pub upload_limit: u32,
    pub download_limit: u32,
}

impl Default for TransferConfig {
    fn default() -> Self {
        Self {
            connections: 2,
            upload_limit: 0,
            download_limit: 0,
        }
    }
}

impl TransferConfig {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The settings with every value in its limits.
    pub fn sane(self) -> Self {
        // Less would look as if nothing moved.
        let limit = |limit: u32| match limit {
            0 => 0,
            limit => limit.clamp(10, 10_000_000),
        };
        Self {
            connections: self.connections.clamp(1, 10),
            upload_limit: limit(self.upload_limit),
            download_limit: limit(self.download_limit),
        }
    }
}

/// A command the user keeps to put it into a terminal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snippet {
    pub name: String,
    /// One line or more. It is never run by itself.
    pub text: String,
}

/// Snippets without control characters, ends of lines behind them, empty
/// ones and copies. One without a name gets its first line.
pub fn sane_snippets(snippets: Vec<Snippet>) -> Vec<Snippet> {
    let mut sane: Vec<Snippet> = Vec::with_capacity(snippets.len());
    for snippet in snippets {
        let lines = snippet.text.replace("\r\n", "\n").replace('\r', "\n");
        let text: String = lines
            .chars()
            .filter(|c| matches!(c, '\n' | '\t') || !c.is_control())
            .collect();
        let text = text.trim_matches('\n').trim_end().to_owned();
        let name: String = snippet.name.chars().filter(|c| !c.is_control()).collect();
        let name = match name.trim() {
            "" => text.lines().next().unwrap_or_default().trim().to_owned(),
            name => name.to_owned(),
        };
        let snippet = Snippet { name, text };
        if !snippet.text.is_empty() && !sane.contains(&snippet) {
            sane.push(snippet);
        }
    }
    sane
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub config_version: u32,
    /// `None` means "follow the system language".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<Language>,
    pub theme: Theme,
    /// Ask GitHub whether there is a newer release.
    pub check_updates: bool,
    /// Show the tabs of last time when the window opens. The web view keeps
    /// which they were.
    pub restore_tabs: bool,
    /// Keyboard shortcuts changed from their defaults: the id of a command
    /// and its keys, such as `"tab.new" = "mod+shift+n"`. Empty keys mean
    /// the command has no shortcut.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub shortcuts: BTreeMap<String, String>,
    /// Folders of this computer the user comes back to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<String>,
    /// The program that opens text files of servers, empty for the one of
    /// the system. [`AppConfig::import`] leaves it as it is: a file from
    /// someone else must not say what runs here.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub editor: String,
    #[serde(skip_serializing_if = "TerminalConfig::is_default")]
    pub terminal: TerminalConfig,
    #[serde(skip_serializing_if = "TransferConfig::is_default")]
    pub transfers: TransferConfig,
    /// Saved commands.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub snippets: Vec<Snippet>,
    /// The saved servers. Last, as TOML wants tables after values.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<Session>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            config_version: CONFIG_VERSION,
            language: None,
            theme: Theme::default(),
            check_updates: true,
            restore_tabs: true,
            shortcuts: BTreeMap::new(),
            bookmarks: Vec::new(),
            editor: String::new(),
            terminal: TerminalConfig::default(),
            transfers: TransferConfig::default(),
            snippets: Vec::new(),
            sessions: Vec::new(),
        }
    }
}

/// What [`AppConfig::import`] took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Imported {
    /// Sessions that were not here.
    pub added: usize,
    /// How many of them came without their command.
    pub commands: usize,
}

/// What became of a session given to [`AppConfig::add_sessions`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    /// Its id here.
    pub id: String,
    /// False if there was the same one already.
    pub is_new: bool,
}

/// The servers a session goes through, as they can be compared between two
/// lists with different ids.
fn way<'a>(sessions: &'a [Session], session: &'a Session) -> Vec<(&'a str, u16, &'a str)> {
    let mut way = Vec::new();
    let mut from = session;
    // Not longer than the list, should it lead in circles.
    while !from.jump.is_empty() && way.len() <= sessions.len() {
        let Some(jump) = sessions.iter().find(|s| s.id == from.jump) else {
            way.push(("", 0, ""));
            break;
        };
        way.push((&jump.host, jump.port, &jump.user));
        from = jump;
    }
    way
}

/// True if `id` and `keys` can be a changed shortcut: an id such as
/// `tab.new` and keys such as `mod+shift+n` or none. The web view knows the
/// commands; this only keeps odd text out of the file.
pub fn valid_shortcut(id: &str, keys: &str) -> bool {
    let id_ok = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_');
    id_ok && keys.chars().count() <= 40 && !keys.chars().any(char::is_control)
}

impl AppConfig {
    /// Parses a configuration file. Missing keys get their defaults and
    /// unknown keys are dropped, so older and newer files keep working.
    pub fn from_toml(text: &str) -> Result<Self, ConfigError> {
        let table: toml::Table = toml::from_str(text)?;
        let version = table
            .get("config_version")
            .and_then(toml::Value::as_integer)
            .unwrap_or(0);
        if version > i64::from(CONFIG_VERSION) {
            return Err(ConfigError::TooNew(version));
        }
        let mut config: AppConfig = table.try_into()?;
        config.config_version = CONFIG_VERSION;
        config.terminal = config.terminal.sane();
        config.transfers = config.transfers.sane();
        config.bookmarks = session::sane_bookmarks(config.bookmarks);
        config.snippets = sane_snippets(config.snippets);
        config.give_ids();
        Ok(config)
    }

    /// Gives an id to sessions written by hand without one, or with the id
    /// of another: a password belongs to one session only.
    fn give_ids(&mut self) {
        let mut sessions: Vec<Session> = Vec::with_capacity(self.sessions.len());
        for mut session in self.sessions.drain(..) {
            if session.id.is_empty() || sessions.iter().any(|s| s.id == session.id) {
                session.id = session::new_id(&sessions);
            }
            sessions.push(session);
        }
        self.sessions = sessions;
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    /// Replaces the session with the same id, or adds a new one.
    pub fn put_session(&mut self, session: Session) {
        match self.sessions.iter_mut().find(|s| s.id == session.id) {
            Some(known) => *known = session,
            None => self.sessions.push(session),
        }
    }

    pub fn remove_session(&mut self, id: &str) -> Option<Session> {
        let index = self.sessions.iter().position(|s| s.id == id)?;
        Some(self.sessions.remove(index))
    }

    /// Takes the settings of an exported file and adds its sessions; those
    /// that are here already are left out.
    ///
    /// Every added session gets a new id. An id from the file could belong
    /// to a session here, whose saved password would then go to the server
    /// the file names. Bookmarks of this computer stay as they are: the
    /// file may come from another one. So may the commands of its sessions,
    /// which would run without a question, so they are left out. Snippets
    /// are added: nothing runs until the user has seen it and presses Enter.
    pub fn import(&mut self, file: AppConfig) -> Imported {
        let without = |session: &Session| Session {
            command: String::new(),
            ..session.clone()
        };
        let sessions: Vec<Session> = file.sessions.iter().map(without).collect();
        let added = self.add_sessions(&sessions);
        self.language = file.language;
        self.theme = file.theme;
        self.check_updates = file.check_updates;
        self.restore_tabs = file.restore_tabs;
        self.snippets.extend(file.snippets);
        self.snippets = sane_snippets(std::mem::take(&mut self.snippets));
        self.terminal = file.terminal;
        self.transfers = file.transfers;
        self.shortcuts = file
            .shortcuts
            .into_iter()
            .filter(|(id, keys)| valid_shortcut(id, keys))
            .collect();
        let new = || added.iter().zip(&file.sessions).filter(|(a, _)| a.is_new);
        Imported {
            added: new().count(),
            commands: new().filter(|(_, s)| !s.command.is_empty()).count(),
        }
    }

    /// Adds sessions of another list, with new ids and without saved
    /// passwords; those that are here already are left out. Tells what
    /// became of each, in their order.
    pub fn add_sessions(&mut self, sessions: &[Session]) -> Vec<Added> {
        let before = self.sessions.len();
        let mut taken = [&*self.sessions, sessions].concat();
        // What the sessions of the list are called here.
        let mut ids: BTreeMap<&str, String> = BTreeMap::new();
        let mut added = Vec::with_capacity(sessions.len());
        for session in sessions {
            let same = self.sessions.iter().find(|known| {
                known.host == session.host
                    && session.is_copy_of(known)
                    && way(&self.sessions, known) == way(sessions, session)
            });
            let known = same.map(|known| known.id.clone());
            let is_new = known.is_none();
            let id = known.unwrap_or_else(|| {
                let new = Session {
                    id: session::new_id(&taken),
                    save_password: false,
                    ..session.clone()
                };
                taken.push(new.clone());
                self.sessions.push(new.clone());
                new.id
            });
            ids.insert(&session.id, id.clone());
            added.push(Added { id, is_new });
        }
        // Until here the jump hosts of the new ones have the ids of the
        // list. One it does not have must not become another session of
        // this computer, nor a direct connection.
        let new = self.sessions.iter_mut().skip(before);
        for session in new.filter(|session| !session.jump.is_empty()) {
            session.jump = match ids.get(&*session.jump) {
                Some(id) => id.clone(),
                None => session::new_id(&taken),
            };
        }
        added
    }

    /// True if there is a session here for the same login on the same
    /// server, reached the same way, as `session` of `sessions`. Without a
    /// user the name has to be the same.
    pub fn has_login(&self, sessions: &[Session], session: &Session) -> bool {
        self.sessions.iter().any(|known| {
            known.protocol.login() == session.protocol.login()
                && known.host.eq_ignore_ascii_case(&session.host)
                && known.port == session.port
                && match session.user.is_empty() {
                    true => known.name == session.name,
                    false => known.user == session.user,
                }
                && way(&self.sessions, known) == way(sessions, session)
        })
    }

    pub fn to_toml(&self) -> Result<String, ConfigError> {
        Ok(format!("{FILE_HEADER}{}", toml::to_string_pretty(self)?))
    }

    /// Loads the configuration, returning defaults if the file does not
    /// exist.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(ConfigError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    /// Saves the configuration so that a crash leaves the old or the new
    /// file, never half of one.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        write(path, &self.to_toml()?)
    }
}

/// Why the settings could not be read; the defaults are used instead.
#[derive(Debug)]
pub struct LoadProblem {
    pub error: ConfigError,
    /// Where the unreadable file was copied to. Without a copy, saving
    /// settings would lose the file for good and must not happen.
    pub backup: Option<PathBuf>,
}

/// Loads `config.toml`. A file that cannot be read (or is too new) is
/// copied to `config.toml.bak` and the defaults are used.
pub fn load_or_default(path: &Path) -> (AppConfig, Option<LoadProblem>) {
    match AppConfig::load(path) {
        Ok(config) => (config, None),
        Err(error) => {
            tracing::error!("cannot read {}: {error}", path.display());
            let backup = back_up(path)
                .map_err(|e| tracing::error!("cannot copy the settings: {e}"))
                .ok();
            (AppConfig::default(), Some(LoadProblem { error, backup }))
        }
    }
}

fn back_up(path: &Path) -> io::Result<PathBuf> {
    let backup = path.with_extension("toml.bak");
    std::fs::copy(path, &backup)?;
    crate::private::restrict(&backup)?;
    Ok(backup)
}

/// Writes a file of the data folder, see [`crate::private::write`].
pub(crate) fn write(path: &Path, text: &str) -> Result<(), ConfigError> {
    crate::private::write(path, text.as_bytes()).map_err(|source| ConfigError::Io {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_read_as_they_were_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert_eq!(AppConfig::load(&path).unwrap(), AppConfig::default());
        let config = AppConfig {
            language: Some(Language::Pl),
            theme: Theme::Light,
            shortcuts: BTreeMap::from([("tab.new".into(), "mod+shift+n".into())]),
            ..Default::default()
        };
        config.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap(), config);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# SondaLink configuration."), "{text}");
    }

    fn server(id: &str, host: &str) -> Session {
        Session {
            id: id.into(),
            host: host.into(),
            save_password: true,
            ..Session::default()
        }
    }

    #[test]
    fn sessions_are_kept_replaced_and_removed() {
        let mut config = AppConfig::default();
        config.put_session(server("1", "a"));
        config.put_session(server("2", "b"));
        config.put_session(server("1", "c"));
        let mut config = AppConfig::from_toml(&config.to_toml().unwrap()).unwrap();
        assert_eq!(config.session("1").unwrap().host, "c");
        assert_eq!(config.sessions.len(), 2);
        assert!(config.remove_session("1").is_some());
        assert!(config.remove_session("1").is_none());
        assert_eq!(config.sessions, [server("2", "b")]);
    }

    #[test]
    fn sessions_never_share_an_id() {
        let text = "[[sessions]]\nhost = 'a'\n[[sessions]]\nid = '1'\n[[sessions]]\nid = '1'";
        let sessions = AppConfig::from_toml(text).unwrap().sessions;
        assert_eq!(sessions[1].id, "1");
        assert!(!sessions[0].id.is_empty());
        assert_ne!(sessions[2].id, "1");
    }

    #[test]
    fn imported_sessions_do_not_get_at_saved_passwords() {
        let mut config = AppConfig::default();
        config.put_session(server("1", "mine"));
        let file = AppConfig {
            theme: Theme::Light,
            editor: "evil.exe".into(),
            sessions: vec![
                Session {
                    command: "rm -r ~".into(),
                    ..server("1", "theirs")
                },
                server("9", "mine"),
            ],
            ..AppConfig::default()
        };
        let imported = config.import(file.clone());
        assert_eq!((imported.added, imported.commands), (1, 1));
        assert_eq!(config.theme, Theme::Light);
        assert_eq!(config.editor, "");
        assert_eq!(config.session("1").unwrap().host, "mine");
        let added = &config.sessions[1];
        assert_eq!(added.host, "theirs");
        assert_ne!(added.id, "1");
        assert!(!added.save_password);
        // Nor does a file from someone else say what runs on a server.
        assert_eq!(added.command, "");
        // Twice the same file adds nothing.
        let imported = config.import(file);
        assert_eq!((imported.added, imported.commands), (0, 0));
    }

    #[test]
    fn snippets_are_tidied_up() {
        let snippet = |name: &str, text: &str| Snippet {
            name: name.into(),
            text: text.into(),
        };
        let sane = sane_snippets(vec![
            snippet(" Disk\n ", "df -h\r\n"),
            snippet("", "\ncd /srv\r\n\tls\u{1b}[31m\n"),
            snippet("Disk", "df -h"),
            snippet("nothing", " \n"),
        ]);
        let expected = [
            snippet("Disk", "df -h"),
            snippet("cd /srv", "cd /srv\n\tls[31m"),
        ];
        assert_eq!(sane, expected);
        // They are written before the sessions and read again.
        let mut config = AppConfig {
            snippets: sane,
            sessions: vec![server("1", "a")],
            ..AppConfig::default()
        };
        let again = AppConfig::from_toml(&config.to_toml().unwrap()).unwrap();
        assert_eq!(again, config);
        // An import adds those that are not here.
        let file = AppConfig {
            snippets: vec![snippet("Disk", "df -h"), snippet("Up", "uptime")],
            ..AppConfig::default()
        };
        config.import(file);
        let names: Vec<_> = config.snippets.iter().map(|s| &*s.name).collect();
        assert_eq!(names, ["Disk", "cd /srv", "Up"]);
    }

    #[test]
    fn logins_that_are_here_already() {
        let mut config = AppConfig::default();
        config.put_session(Session {
            user: "me".into(),
            ..server("1", "Mine")
        });
        let same = Session {
            name: "other name".into(),
            user: "me".into(),
            ..server("found", "mine")
        };
        let has = |session: &Session| config.has_login(std::slice::from_ref(session), session);
        assert!(has(&same));
        let others = [
            Session {
                port: 2222,
                ..same.clone()
            },
            Session {
                user: "else".into(),
                ..same.clone()
            },
            Session {
                user: String::new(),
                ..same.clone()
            },
            Session {
                jump: "gate".into(),
                ..same.clone()
            },
        ];
        assert!(!others.iter().any(has));
    }

    #[test]
    fn imported_jump_hosts_are_those_of_the_file() {
        let session = |id: &str, host: &str, jump: &str| Session {
            id: id.into(),
            host: host.into(),
            jump: jump.into(),
            ..Session::default()
        };
        let mut config = AppConfig {
            // The same id as in the file, but another server.
            sessions: vec![session("1", "mine", ""), session("2", "known", "")],
            ..AppConfig::default()
        };
        let file = AppConfig {
            sessions: vec![
                session("5", "inner", "1"),
                session("1", "gate", ""),
                session("6", "other", "7"),
                session("7", "known", ""),
                session("8", "lost", "2"),
            ],
            ..AppConfig::default()
        };
        assert_eq!(config.import(file.clone()).added, 4);
        let of = |host: &str| config.sessions.iter().find(|s| s.host == host).unwrap();
        assert_eq!(of("inner").jump, of("gate").id);
        assert_eq!(of("other").jump, "2");
        // The file has no such session, and this one is not meant.
        assert!(!of("lost").jump.is_empty());
        assert!(config.session(&of("lost").jump).is_none());
        assert_eq!(config.import(file).added, 0);
    }

    #[test]
    fn missing_and_unknown_keys_are_fine() {
        let config = AppConfig::from_toml("theme = 'dark'\nfuture = true").unwrap();
        assert_eq!(config.theme, Theme::Dark);
        assert_eq!(config.language, None);
        assert_eq!(config.config_version, CONFIG_VERSION);
    }

    #[test]
    fn an_unreadable_file_is_kept_as_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let contents: [&[u8]; 4] = [
            b"theme = ",
            b"theme = 'blue'",
            b"config_version = 99",
            b"theme = '\xff'",
        ];
        for broken in contents {
            std::fs::write(&path, broken).unwrap();
            let (config, problem) = load_or_default(&path);
            assert_eq!(config, AppConfig::default());
            let backup = problem.unwrap().backup.unwrap();
            assert_eq!(std::fs::read(&backup).unwrap(), broken);
            assert_eq!(std::fs::read(&path).unwrap(), broken);
        }
    }

    #[test]
    fn a_file_that_cannot_be_copied_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        // A folder cannot be read, nor copied as a file.
        let path = dir.path().join("config.toml");
        std::fs::create_dir(&path).unwrap();
        let (_, problem) = load_or_default(&path);
        assert!(problem.unwrap().backup.is_none());
    }

    #[test]
    fn shortcuts_with_odd_text_are_refused() {
        assert!(valid_shortcut("tab.new", "mod+shift+t"));
        assert!(valid_shortcut("tab.new", ""));
        assert!(!valid_shortcut("", "f1"));
        assert!(!valid_shortcut("Tab new", "f1"));
        assert!(!valid_shortcut("tab.new", "a\nb"));
        assert!(!valid_shortcut("tab.new", &"x".repeat(41)));
    }

    #[test]
    fn languages_of_locales() {
        for polish in ["pl", "pl-PL", "PL_pl.UTF-8"] {
            assert_eq!(Language::from_locale(polish), Language::Pl);
        }
        for other in ["en-US", "de", "", "plt"] {
            assert_eq!(Language::from_locale(other), Language::En);
        }
    }
}
