//! Sessions of other programs: FileZilla, PuTTY, OpenSSH and MobaXterm.
//!
//! Their files are only read. What is found is shown first, and only what
//! the user picks becomes a session, see [`Found::chosen`] and
//! [`AppConfig::add_sessions`](crate::config::AppConfig::add_sessions).

mod filezilla;
mod mobaxterm;
mod openssh;
mod putty;

use std::io::Read as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::secrets::Secret;
use crate::session::{Auth, Problem, Session, Tunnel, TunnelKind};

/// Larger than any list of servers.
const LARGEST_FILE: u64 = 16 << 20;
const MOST_SESSIONS: usize = 5000;
/// As many jump hosts as a connection can go through.
const MOST_JUMPS: usize = 8;

/// A program sessions are taken over from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    FileZilla,
    Putty,
    OpenSsh,
    MobaXterm,
}

/// Where a program keeps its sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A file, or for PuTTY on Unix a folder.
    Path(PathBuf),
    /// PuTTY on Windows.
    Registry,
}

impl Place {
    /// The place as the user knows it.
    pub fn shown(&self) -> String {
        match self {
            Self::Path(path) => path.display().to_string(),
            Self::Registry => format!("HKEY_CURRENT_USER\\{}", putty::REGISTRY_KEY),
        }
    }
}

/// What the files of other programs take for granted about the computer.
#[derive(Debug, Clone, Default)]
pub struct Machine {
    pub home: Option<PathBuf>,
    /// The folder programs keep their settings in: `%APPDATA%` or
    /// `~/.config`.
    pub settings: Option<PathBuf>,
    /// Who is logged in to the computer.
    pub user: String,
}

impl Machine {
    pub fn this() -> Self {
        let var = |name| std::env::var_os(name).filter(|value| !value.is_empty());
        let home = std::env::home_dir().filter(|home| !home.as_os_str().is_empty());
        let settings = match cfg!(windows) {
            true => var("APPDATA").map(PathBuf::from),
            false => var("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| home.as_ref().map(|home| home.join(".config"))),
        };
        let user = ["USERNAME", "USER", "LOGNAME"].into_iter().find_map(var);
        Self {
            home,
            settings,
            user: user.map_or_else(String::new, |user| user.to_string_lossy().into_owned()),
        }
    }
}

impl Source {
    pub const ALL: [Source; 4] = [Self::FileZilla, Self::Putty, Self::OpenSsh, Self::MobaXterm];

    /// The place the program uses on this computer, if there is one.
    pub fn usual_place(self, machine: &Machine) -> Option<Place> {
        if self == Self::Putty && cfg!(windows) {
            return putty::in_registry().then_some(Place::Registry);
        }
        // Part by part, so that Windows shows one kind of slash.
        let below = |folder: &Option<PathBuf>, path: &str| {
            let mut whole = folder.clone()?;
            whole.extend(path.split('/'));
            Some(whole)
        };
        let places = match self {
            Self::FileZilla => vec![
                below(&machine.settings, "FileZilla/sitemanager.xml"),
                below(&machine.settings, "filezilla/sitemanager.xml"),
                below(&machine.home, ".config/filezilla/sitemanager.xml"),
                below(&machine.home, ".filezilla/sitemanager.xml"),
            ],
            Self::Putty => vec![
                below(&machine.settings, "putty/sessions"),
                below(&machine.home, ".putty/sessions"),
            ],
            Self::OpenSsh => vec![below(&machine.home, ".ssh/config")],
            Self::MobaXterm => vec![below(&machine.settings, "MobaXterm/MobaXterm.ini")],
        };
        let place = places.into_iter().flatten().find(|path| path.exists())?;
        Some(Place::Path(place))
    }

    /// Reads the sessions at `place`. This reads the disk.
    pub fn read(self, place: &Place, machine: &Machine) -> Result<Found, ImportError> {
        let mut found = match (self, place) {
            (Self::Putty, Place::Registry) => putty::read_registry()?,
            (_, Place::Registry) => return Err(ImportError::other_file("no file")),
            (Self::Putty, Place::Path(folder)) => putty::read_folder(folder)?,
            (Self::FileZilla, Place::Path(file)) => filezilla::read(&read_file(file)?)?,
            (Self::MobaXterm, Place::Path(file)) => mobaxterm::read(&text_of(&read_file(file)?))?,
            (Self::OpenSsh, Place::Path(file)) => openssh::read(file, machine)?,
        };
        found.drop_lost();
        Ok(found)
    }
}

/// Why nothing could be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportError {
    /// Text key of what happened.
    pub key: &'static str,
    /// What the system or the parser says. It never quotes a file, as that
    /// could be a password.
    pub details: String,
}

impl ImportError {
    fn unreadable(error: impl std::fmt::Display) -> Self {
        Self {
            key: "import.error_unreadable",
            details: error.to_string(),
        }
    }

    fn other_file(details: impl std::fmt::Display) -> Self {
        Self {
            key: "import.error_other_file",
            details: details.to_string(),
        }
    }
}

/// Something about a found session the user should know before taking it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Note {
    /// The other program would go on without TLS; SondaLink does not.
    NeedsTls,
    /// It has tunnels SondaLink cannot make.
    TunnelsLeftOut,
    /// Its password is locked with a master password.
    PasswordLocked,
}

/// A session of another program, not saved yet.
#[derive(Debug, Clone)]
pub struct FoundSession {
    /// Its id and that of its jump host only count within [`Found`]. The
    /// user can be empty: PuTTY asks for it.
    pub session: Session,
    /// Empty if there was none.
    pub password: Secret,
    pub notes: Vec<Note>,
}

/// Why a session cannot be taken over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// Another kind of connection, such as telnet or RDP.
    Protocol,
    /// It goes through a proxy or a command SondaLink does not have.
    Proxy,
    /// Its jump host cannot be taken over.
    Jump,
    /// There is no address, or it is not a valid one.
    Address,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub name: String,
    pub reason: Reason,
}

/// Everything found in one place.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub sessions: Vec<FoundSession>,
    pub skipped: Vec<Skipped>,
}

/// A jump host as another program names it, empty where it does not.
#[derive(Debug, Clone, Copy, Default)]
struct JumpHost<'a> {
    host: &'a str,
    port: &'a str,
    user: &'a str,
    key_file: &'a str,
    folder: &'a str,
}

/// Text of another program for one line of ours.
fn clean(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
    text.trim().to_owned()
}

/// Stands in for a user who is not known yet.
const NOBODY: &str = "?";

impl Found {
    /// Adds a session, or tells why not. Returns its id.
    fn add(
        &mut self,
        session: Session,
        port: &str,
        password: Secret,
        notes: Vec<Note>,
    ) -> Option<String> {
        if self.sessions.len() >= MOST_SESSIONS {
            return None;
        }
        let ssh_without_user =
            session.protocol == Default::default() && session.user.trim().is_empty();
        let mut session = Session {
            name: clean(&session.name),
            folder: clean(&session.folder),
            ..session
        };
        if ssh_without_user {
            session.user = NOBODY.into();
            if session.name.is_empty() {
                session.name = clean(&session.host);
            }
        }
        let name = match session.name.is_empty() {
            true => clean(&session.host),
            false => session.name.clone(),
        };
        let mut session = match session.checked(port) {
            Ok(session) => session,
            Err(problems) if problems == [Problem::KeyFile] => {
                session.auth = Auth::Password;
                match session.checked(port) {
                    Ok(session) => session,
                    Err(_) => return self.skip(&name, Reason::Address),
                }
            }
            Err(_) => return self.skip(&name, Reason::Address),
        };
        if ssh_without_user {
            session.user.clear();
        }
        session.id = format!("found-{}", self.sessions.len());
        for (number, tunnel) in session.tunnels.iter_mut().enumerate() {
            tunnel.id = format!("{}", number + 1);
        }
        let id = session.id.clone();
        self.sessions.push(FoundSession {
            session,
            password,
            notes,
        });
        Some(id)
    }

    fn skip<T>(&mut self, name: &str, reason: Reason) -> Option<T> {
        let skipped = Skipped {
            name: clean(name),
            reason,
        };
        if self.skipped.len() < MOST_SESSIONS && !self.skipped.contains(&skipped) {
            self.skipped.push(skipped);
        }
        None
    }

    /// The id of the session for a jump host that has none of its own in
    /// the other program. `jump` is the one before it.
    fn jump_host(&mut self, host: JumpHost, jump: &str) -> Option<String> {
        let port = match host.port {
            "" | "0" | "-1" => "22",
            port => port,
        };
        let known = self.sessions.iter().find(|found| {
            let session = &found.session;
            session.host == host.host
                && session.user == host.user
                && session.port.to_string() == port
                && session.jump == jump
        });
        if let Some(known) = known {
            return Some(known.session.id.clone());
        }
        let session = Session {
            folder: host.folder.into(),
            host: host.host.into(),
            user: host.user.into(),
            auth: match host.key_file {
                "" => Auth::Password,
                _ => Auth::Key,
            },
            key_file: host.key_file.into(),
            jump: jump.into(),
            ..Session::default()
        };
        self.add(session, port, Secret::default(), Vec::new())
    }

    fn set_jump(&mut self, id: &str, jump: String) {
        if let Some(found) = self.sessions.iter_mut().find(|f| f.session.id == id) {
            found.session.jump = jump;
        }
    }

    fn get(&self, id: &str) -> Option<&FoundSession> {
        self.sessions.iter().find(|found| found.session.id == id)
    }

    /// The jump hosts of `session`, or `None` if they do not lead anywhere.
    fn way(&self, session: &Session) -> Option<Vec<String>> {
        let mut way = Vec::new();
        let mut jump = &session.jump;
        while !jump.is_empty() {
            let next = self.get(jump).filter(|_| way.len() < MOST_JUMPS)?;
            way.push(jump.clone());
            jump = &next.session.jump;
        }
        Some(way)
    }

    /// Moves sessions whose jump host is missing, or leads in circles, to
    /// the skipped ones: without it they would never connect.
    fn drop_lost(&mut self) {
        let lost: Vec<String> = self
            .sessions
            .iter()
            .filter(|found| self.way(&found.session).is_none())
            .map(|found| found.session.id.clone())
            .collect();
        for id in lost {
            if let Some(index) = self.sessions.iter().position(|f| f.session.id == id) {
                let name = self.sessions.remove(index).session.name;
                self.skip::<()>(&name, Reason::Jump);
            }
        }
    }

    /// The sessions with the ids `picked` and the jump hosts they need, in
    /// their order here. Those without a user get `user`.
    pub fn chosen(&self, picked: &[String], user: &str) -> Vec<FoundSession> {
        let mut wanted: std::collections::HashSet<String> = picked.iter().cloned().collect();
        for id in picked {
            let way = self.get(id).and_then(|found| self.way(&found.session));
            wanted.extend(way.unwrap_or_default());
        }
        let mut chosen: Vec<FoundSession> = self
            .sessions
            .iter()
            .filter(|found| wanted.contains(&found.session.id))
            .cloned()
            .collect();
        for found in &mut chosen {
            if found.session.user.is_empty() {
                found.session.user = user.trim().to_owned();
            }
        }
        chosen
    }
}

/// A tunnel as the other programs write it, `None` if it is not one of
/// ours.
fn tunnel(kind: TunnelKind, listen: &str, target: &str) -> Option<Tunnel> {
    let (address, port) = place_of(listen);
    let (host, host_port) = match kind {
        TunnelKind::Socks => ("", ""),
        _ => place_of(target),
    };
    let tunnel = Tunnel {
        kind,
        listen: address.into(),
        host: host.into(),
        ..Tunnel::default()
    };
    tunnel.checked(port, host_port).ok()
}

/// Splits `host:port`; a port alone has no host. IPv6 addresses are in
/// brackets.
fn place_of(text: &str) -> (&str, &str) {
    text.trim().rsplit_once(':').unwrap_or(("", text.trim()))
}

/// Splits `user@host:port` into user, host and port. What is missing is
/// empty.
fn login_of(text: &str) -> (&str, &str, &str) {
    let (user, place) = text.trim().rsplit_once('@').unwrap_or(("", text.trim()));
    let (host, port) = match place.rsplit_once(':') {
        // The colons of an IPv6 address are no port.
        Some((host, port)) if !host.contains(':') || host.ends_with(']') => (host, port),
        _ => (place, ""),
    };
    (user, host, port)
}

/// The bytes of a file, wiped when dropped: there can be passwords in them.
fn read_file(path: &Path) -> Result<Zeroizing<Vec<u8>>, ImportError> {
    let file = std::fs::File::open(path).map_err(ImportError::unreadable)?;
    let size = file.metadata().map_or(0, |data| data.len());
    if size > LARGEST_FILE {
        return Err(ImportError::other_file(format!("{size} B")));
    }
    // All at once, as growing would leave copies behind.
    let mut bytes = Zeroizing::new(Vec::with_capacity(size as usize + 1));
    file.take(LARGEST_FILE)
        .read_to_end(&mut bytes)
        .map_err(ImportError::unreadable)?;
    Ok(bytes)
}

/// Text in UTF-8 or UTF-16, or else in the old letters of the computer.
fn text_of(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], number: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| number(*pair))
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => old_letters(bytes),
        },
    }
}

#[cfg(windows)]
fn old_letters(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_ACP};
    let Ok(length) = i32::try_from(bytes.len()) else {
        return String::new();
    };
    // No code page has more UTF-16 units than bytes.
    let mut wide = vec![0u16; bytes.len()];
    // SAFETY: both buffers are as long as said and live through the call.
    let written = unsafe {
        MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), length, wide.as_mut_ptr(), length)
    };
    wide.truncate(usize::try_from(written).unwrap_or(0));
    String::from_utf16_lossy(&wide)
}

/// These files come from Windows, whose code page is not known here.
#[cfg(not(windows))]
fn old_letters(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(jumps: &[(&str, &str)]) -> Found {
        let mut found = Found::default();
        for (host, jump) in jumps {
            let session = Session {
                host: (*host).into(),
                jump: (*jump).into(),
                ..Session::default()
            };
            found.add(session, "22", Secret::default(), Vec::new());
        }
        found
    }

    #[test]
    fn jump_hosts_come_along_and_users_are_filled_in() {
        let found = found(&[("gate", ""), ("other", ""), ("inner", "found-0")]);
        let chosen = found.chosen(&["found-2".into()], " me ");
        let hosts: Vec<_> = chosen.iter().map(|f| &*f.session.host).collect();
        assert_eq!(hosts, ["gate", "inner"]);
        assert!(chosen.iter().all(|f| f.session.user == "me"));
        assert_eq!(chosen[1].session.name, "inner");
    }

    #[test]
    fn sessions_whose_jump_host_leads_nowhere_are_left_out() {
        let mut found = found(&[
            ("a", "found-1"),
            ("b", "found-0"),
            ("c", "gone"),
            ("through-c", "found-2"),
            ("d", ""),
        ]);
        found.drop_lost();
        assert_eq!(found.sessions.len(), 1);
        assert_eq!(found.sessions[0].session.host, "d");
        assert_eq!(found.skipped.len(), 4);
        assert!(found.skipped.iter().all(|s| s.reason == Reason::Jump));
    }

    #[test]
    fn odd_servers_are_skipped_and_odd_names_cleaned() {
        let mut found = Found::default();
        let session = Session {
            name: "a\u{1b}[31m\nb".into(),
            host: "x y".into(),
            ..Session::default()
        };
        assert_eq!(
            found.add(session.clone(), "22", Secret::default(), Vec::new()),
            None
        );
        let good = Session {
            name: "c\u{1b}[31m\nd".into(),
            host: "x".into(),
            ..session
        };
        let port = found.add(good.clone(), "70000", Secret::default(), Vec::new());
        assert_eq!(port, None);
        found
            .add(good, "22", Secret::default(), Vec::new())
            .unwrap();
        assert_eq!(found.skipped.len(), 2);
        assert_eq!(found.sessions[0].session.name, "c[31md");
    }

    #[test]
    fn passwords_are_not_printed() {
        let mut found = Found::default();
        let session = Session {
            host: "x".into(),
            ..Session::default()
        };
        found.add(session, "22", "hunter2".into(), Vec::new());
        assert!(!format!("{found:?}").contains("hunter2"));
    }

    #[test]
    fn logins_and_places() {
        assert_eq!(login_of("me@host:2222"), ("me", "host", "2222"));
        assert_eq!(login_of("a@b@host"), ("a@b", "host", ""));
        assert_eq!(login_of("::1"), ("", "::1", ""));
        assert_eq!(login_of("me@[::1]:22"), ("me", "[::1]", "22"));
        let local = tunnel(TunnelKind::Local, "8080", "[::1]:80").unwrap();
        assert_eq!((&*local.listen, local.port), ("127.0.0.1", 8080));
        assert_eq!((&*local.host, local.host_port), ("::1", 80));
        assert!(tunnel(TunnelKind::Local, "/run/x.sock", "a:1").is_none());
        assert!(tunnel(TunnelKind::Remote, "1080", "").is_none());
    }

    #[test]
    fn letters_of_files() {
        assert_eq!(text_of("ż".as_bytes()), "ż");
        assert_eq!(text_of(b"\xEF\xBB\xBFa"), "a");
        assert_eq!(text_of(b"\xFF\xFEa\0|\x01"), "aż");
        assert_eq!(text_of(b"a\xB3b").chars().count(), 3);
    }

    #[test]
    fn large_files_are_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(LARGEST_FILE + 1).unwrap();
        assert!(read_file(&path).is_err());
        assert!(read_file(dir.path()).is_err());
    }
}
