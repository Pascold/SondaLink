//! Saved servers.

use serde::{Deserialize, Serialize};

use crate::files::name;
use crate::secrets::Secret;

pub const SSH_PORT: u16 = 22;
const FTP_PORT: u16 = 21;
const IMPLICIT_FTPS_PORT: u16 = 990;

/// Who logs in to a public FTP server.
const ANONYMOUS: &str = "anonymous";

/// How SondaLink talks to a server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Protocol {
    /// Terminals, and files over SFTP.
    #[default]
    Ssh,
    /// The same connection, but it opens the files instead of a terminal,
    /// which not every account has.
    Sftp,
    /// FTP that starts to encrypt before the login (`AUTH TLS`).
    Ftps,
    /// FTP that encrypts from the first byte, on a port of its own.
    FtpsImplicit,
    /// FTP without encryption: everyone on the way can read the password.
    Ftp,
}

impl Protocol {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// True if it is a connection over SSH, whatever it opens.
    pub fn is_ssh(self) -> bool {
        self.login() == Self::Ssh
    }

    /// What it logs in with. Two that differ only in what they open share it.
    pub(crate) fn login(self) -> Self {
        match self {
            Self::Sftp => Self::Ssh,
            other => other,
        }
    }

    pub fn usual_port(self) -> u16 {
        match self {
            Self::Ssh | Self::Sftp => SSH_PORT,
            Self::Ftps | Self::Ftp => FTP_PORT,
            Self::FtpsImplicit => IMPLICIT_FTPS_PORT,
        }
    }
}

/// The letters of file names on an old FTP server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Charset {
    #[default]
    Utf8,
    #[serde(rename = "windows-1250")]
    Windows1250,
    #[serde(rename = "iso-8859-2")]
    Iso88592,
}

impl Charset {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// The colour a session is marked with, to tell servers apart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    #[default]
    None,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl Color {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Which side of a tunnel listens, and where it leads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TunnelKind {
    /// A port of this computer leads to a place the server reaches.
    #[default]
    Local,
    /// A port of the server leads to a place this computer reaches.
    Remote,
    /// A port of this computer is a SOCKS5 proxy: each program says where
    /// it wants to go, and the server goes there.
    Socks,
}

/// Only programs on the same computer get into a tunnel.
const LOOPBACK: &str = "127.0.0.1";

/// A saved tunnel through the server of a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tunnel {
    /// Stable identifier within the session.
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub kind: TunnelKind,
    /// The address that listens; others than the own one of the computer
    /// let its whole network in.
    pub listen: String,
    pub port: u16,
    /// Where it leads; empty for SOCKS5.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub host: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub host_port: u16,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(port: &u16) -> bool {
    *port == 0
}

impl Default for Tunnel {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: TunnelKind::default(),
            listen: LOOPBACK.into(),
            port: 0,
            host: String::new(),
            host_port: 0,
        }
    }
}

impl Tunnel {
    /// The tunnel as it is saved, with the ports as typed. Fails with
    /// every wrong field.
    pub fn checked(&self, port: &str, host_port: &str) -> Result<Tunnel, Vec<Problem>> {
        let mut problems = Vec::new();
        let mut number = |port: &str, problem: Problem| {
            let port = port.trim().parse().unwrap_or(0);
            if port == 0 {
                problems.push(problem);
            }
            port
        };
        let is_socks = self.kind == TunnelKind::Socks;
        let mut tunnel = Tunnel {
            id: self.id.clone(),
            name: self.name.trim().to_owned(),
            kind: self.kind,
            listen: match clean_host(&self.listen) {
                "" => LOOPBACK.to_owned(),
                "*" => "0.0.0.0".to_owned(),
                listen => listen.to_owned(),
            },
            port: number(port, Problem::Port),
            host: String::new(),
            host_port: 0,
        };
        if !is_socks {
            tunnel.host = clean_host(&self.host).to_owned();
            tunnel.host_port = number(host_port, Problem::HostPort);
            if !valid_host(&tunnel.host) {
                problems.push(Problem::Host);
            }
        }
        if !valid_host(&tunnel.listen) {
            problems.push(Problem::Listen);
        }
        if problems.is_empty() {
            Ok(tunnel)
        } else {
            Err(problems)
        }
    }
}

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
    #[serde(skip_serializing_if = "Color::is_default")]
    pub color: Color,
    #[serde(skip_serializing_if = "Protocol::is_default")]
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: Auth,
    /// The private key, for [`Auth::Key`]; `~` is the home folder.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key_file: String,
    /// Keep the password or passphrase in the system password store.
    pub save_password: bool,
    /// The id of the session whose server the connection goes through,
    /// empty for a direct one. Only for SSH.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub jump: String,
    /// Only for FTP; SFTP has no such trouble.
    #[serde(skip_serializing_if = "Charset::is_default")]
    pub charset: Charset,
    /// Folders the file panels open first, as typed: the one of the server
    /// and the one of this computer. Empty for the usual ones.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remote_folder: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub local_folder: String,
    /// Typed into every new terminal, with Enter; empty for nothing.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Folders of the server the user comes back to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<String>,
    /// Last, as TOML wants tables after values.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tunnels: Vec<Tunnel>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            folder: String::new(),
            color: Color::default(),
            protocol: Protocol::default(),
            host: String::new(),
            port: SSH_PORT,
            user: String::new(),
            auth: Auth::default(),
            key_file: String::new(),
            save_password: false,
            jump: String::new(),
            charset: Charset::default(),
            remote_folder: String::new(),
            local_folder: String::new(),
            command: String::new(),
            bookmarks: Vec::new(),
            tunnels: Vec::new(),
        }
    }
}

/// The most bookmarks one place can have.
const MOST_BOOKMARKS: usize = 200;

/// Bookmarks without doubles and without anything that is no path.
pub fn sane_bookmarks(bookmarks: Vec<String>) -> Vec<String> {
    let mut sane: Vec<String> = Vec::new();
    for path in bookmarks {
        let good = !path.is_empty() && path.len() <= 4096 && !has_control(&path);
        if good && !sane.contains(&path) && sane.len() < MOST_BOOKMARKS {
            sane.push(path);
        }
    }
    sane
}

/// A server typed as an address.
#[derive(Debug)]
pub struct Address {
    pub session: Session,
    /// Empty if there was none in it.
    pub password: Secret,
    /// It asks for files and not for a terminal.
    pub files: bool,
    /// The folder it names, empty for none.
    pub folder: String,
}

/// Replaces `%40` and the like in a part of a URL.
pub(crate) fn decode_percent(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let code = match (first, after) {
            (b'%', [high, low, ..]) => std::str::from_utf8(&[*high, *low])
                .ok()
                .and_then(|digits| u8::from_str_radix(digits, 16).ok()),
            _ => None,
        };
        bytes.push(code.unwrap_or(first));
        rest = match code {
            Some(_) => after.get(2..).unwrap_or_default(),
            None => after,
        };
    }
    bytes
}

/// A wrong field of the session form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Host,
    Port,
    User,
    KeyFile,
    /// Not an address of a server.
    Address,
    /// The port a tunnel leads to.
    HostPort,
    /// The address a tunnel listens on.
    Listen,
}

impl Problem {
    pub const ALL: [Problem; 7] = [
        Self::Host,
        Self::Port,
        Self::User,
        Self::KeyFile,
        Self::Address,
        Self::HostPort,
        Self::Listen,
    ];

    /// The text that explains it.
    pub fn text_key(self) -> &'static str {
        match self {
            Problem::Host => "session.problem_host",
            Problem::Port => "session.problem_port",
            Problem::User => "session.problem_user",
            Problem::KeyFile => "session.problem_key_file",
            Problem::Address => "session.problem_address",
            Problem::HostPort => "tunnels.problem_host_port",
            Problem::Listen => "tunnels.problem_listen",
        }
    }
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

/// One line as typed, without anything that is not shown.
fn clean_line(text: &str) -> String {
    let shown: String = text.chars().filter(|c| !c.is_control()).collect();
    shown.trim().to_owned()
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
        let is_ssh = self.protocol.is_ssh();
        // FTP knows nothing but passwords.
        let auth = match is_ssh {
            true => self.auth,
            false => Auth::Password,
        };
        let mut session = Session {
            id: self.id.clone(),
            name: self.name.trim().to_owned(),
            folder: self.folder.trim().to_owned(),
            color: self.color,
            protocol: self.protocol,
            host: clean_host(&self.host).to_owned(),
            port: SSH_PORT,
            user: self.user.trim().to_owned(),
            auth,
            key_file: String::new(),
            save_password: self.save_password && auth.has_secret(),
            jump: match is_ssh {
                true => self.jump.clone(),
                false => String::new(),
            },
            charset: match is_ssh {
                true => Charset::default(),
                false => self.charset,
            },
            remote_folder: clean_line(&self.remote_folder),
            local_folder: clean_line(&self.local_folder),
            command: match self.protocol {
                Protocol::Ssh => clean_line(&self.command),
                _ => String::new(),
            },
            bookmarks: sane_bookmarks(self.bookmarks.clone()),
            tunnels: match is_ssh {
                true => self.tunnels.clone(),
                false => Vec::new(),
            },
        };
        if !valid_host(&session.host) {
            problems.push(Problem::Host);
        }
        match port.trim().parse::<u16>() {
            Ok(port) if port > 0 => session.port = port,
            _ => problems.push(Problem::Port),
        }
        if session.user.is_empty() && !is_ssh {
            session.user = ANONYMOUS.into();
        }
        if session.user.is_empty() || has_control(&session.user) {
            problems.push(Problem::User);
        }
        if auth == Auth::Key {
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

    /// Reads an address typed as `user@host`, `user@host:port`,
    /// `ssh://user@host:port` or `sftp://user@host:port/folder`, also with
    /// `ftp` and `ftps`. The last one starts to encrypt before the login,
    /// but on port 990, where servers encrypt from the start.
    pub fn from_address(address: &str) -> Result<Address, Vec<Problem>> {
        let address = address.trim();
        let (scheme, rest) = match address.split_once("://") {
            Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
            None => (String::new(), address),
        };
        let is_url = !scheme.is_empty();
        let (mut protocol, files) = match &*scheme {
            "" | "ssh" => (Protocol::Ssh, false),
            "sftp" => (Protocol::Sftp, true),
            "ftp" => (Protocol::Ftp, true),
            "ftps" => (Protocol::Ftps, true),
            _ => return Err(vec![Problem::Address]),
        };
        let (rest, path) = match rest.find(['/', '?', '#']) {
            Some(end) if is_url => rest.split_at(end),
            _ => (rest, ""),
        };
        // `/~/x` is a folder in the home folder, and `/` alone means that
        // none was named.
        let folder = match path.strip_prefix("/~") {
            Some(home) if home.is_empty() || home.starts_with('/') => {
                path.strip_prefix('/').unwrap_or_default()
            }
            _ if path == "/" => "",
            _ => path,
        };
        let (login, place) = rest.rsplit_once('@').unwrap_or(("", rest));
        let (user, password) = login.split_once(':').unwrap_or((login, ""));
        let decode = |text: &str| match is_url {
            true => String::from_utf8_lossy(&decode_percent(text)).into_owned(),
            false => text.to_owned(),
        };
        let usual = protocol.usual_port().to_string();
        // The colons of an IPv6 address are no port.
        let (host, port) = match place.rsplit_once(':') {
            Some((host, port)) if !host.contains(':') || host.ends_with(']') => (host, port),
            _ => (place, &*usual),
        };
        if protocol == Protocol::Ftps && port.parse() == Ok(IMPLICIT_FTPS_PORT) {
            protocol = Protocol::FtpsImplicit;
        }
        let session = Session {
            protocol,
            host: host.to_owned(),
            user: decode(user),
            ..Session::default()
        };
        Ok(Address {
            session: session.checked(port)?,
            password: decode(password).into(),
            files,
            folder: match files {
                true => name::escape(&decode_percent(folder)),
                false => String::new(),
            },
        })
    }

    /// A connection of `other` does for this session too.
    pub fn same_login(&self, other: &Session) -> bool {
        let login = |session: &Session| Session {
            name: String::new(),
            folder: String::new(),
            protocol: session.protocol.login(),
            save_password: false,
            charset: Charset::default(),
            tunnels: Vec::new(),
            ..session.for_connections()
        };
        login(self) == login(other)
    }

    /// The session without what only the window needs.
    pub(crate) fn for_connections(&self) -> Session {
        Session {
            color: Color::default(),
            remote_folder: String::new(),
            local_folder: String::new(),
            command: String::new(),
            bookmarks: Vec::new(),
            ..self.clone()
        }
    }

    /// The same as `other` but for the id and what the user can change
    /// without making it another session.
    pub fn is_copy_of(&self, other: &Session) -> bool {
        Session {
            save_password: other.save_password,
            jump: other.jump.clone(),
            ..self.for_connections()
        }
        .same_as(&other.for_connections())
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
            let problems = empty.checked(port).unwrap_err();
            let all = [
                Problem::Host,
                Problem::Port,
                Problem::User,
                Problem::KeyFile,
            ];
            assert_eq!(problems, all);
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
    fn addresses_are_understood() {
        let read = |address: &str| {
            let read = Session::from_address(address).unwrap();
            assert!(!read.files);
            let (s, password) = (read.session, read.password.expose().to_owned());
            (s.user, s.host, s.port, password)
        };
        let expect = |user: &str, host: &str, port, password: &str| {
            (user.to_owned(), host.to_owned(), port, password.to_owned())
        };
        assert_eq!(read(" me@host "), expect("me", "host", 22, ""));
        assert_eq!(read("me@host:2222"), expect("me", "host", 2222, ""));
        assert_eq!(read("me@[::1]:2222"), expect("me", "::1", 2222, ""));
        assert_eq!(read("me@fe80::1"), expect("me", "fe80::1", 22, ""));
        assert_eq!(read("me:p@w%41@host"), expect("me", "host", 22, "p@w%41"));
        assert_eq!(
            read("SSH://a%40b:p%C4%85%@host:23/x"),
            expect("a@b", "host", 23, "pą%")
        );
        for (address, problem) in [
            ("host", Problem::User),
            ("me@", Problem::Host),
            ("me@host:0", Problem::Port),
            ("https://me@host", Problem::Address),
            ("sftp://host/me@x", Problem::User),
        ] {
            let problems = Session::from_address(address).unwrap_err();
            assert_eq!(problems, [problem], "{address}");
        }
    }

    #[test]
    fn addresses_can_name_a_folder() {
        for (address, folder) in [
            ("sftp://me@host", ""),
            ("sftp://me@host/", ""),
            ("sftp://me:pw@host:23/srv/a%20b@c", "/srv/a b@c"),
            ("SFTP://me@host/~/x", "~/x"),
            ("sftp://me@host/~", "~"),
            ("sftp://me@host/~x", "/~x"),
        ] {
            let read = Session::from_address(address).unwrap();
            assert!(read.files);
            assert_eq!(read.session.protocol, Protocol::Sftp);
            assert_eq!((&*read.session.host, &*read.folder), ("host", folder));
        }
    }

    #[test]
    fn files_only_is_still_ssh() {
        let files = Session {
            protocol: Protocol::Sftp,
            auth: Auth::Agent,
            jump: "0123456789abcdef".into(),
            ..session()
        };
        let checked = files.checked("22").unwrap();
        assert_eq!((checked.auth, &checked.jump), (Auth::Agent, &files.jump));
        let text = toml::to_string(&checked).unwrap();
        assert!(text.contains("protocol = \"sftp\""), "{text}");
        assert_eq!(toml::from_str::<Session>(&text).unwrap(), checked);
        let terminal = Session {
            protocol: Protocol::Ssh,
            ..checked.clone()
        };
        assert!(terminal.same_login(&checked));
        assert!(!terminal.same_as(&checked));
    }

    #[test]
    fn addresses_can_be_of_ftp_servers() {
        for (address, protocol, port, user) in [
            ("ftp://host", Protocol::Ftp, 21, "anonymous"),
            ("ftp://me@host:2121/x", Protocol::Ftp, 2121, "me"),
            ("FTPS://me:pw@host", Protocol::Ftps, 21, "me"),
            ("ftps://me@[::1]:990", Protocol::FtpsImplicit, 990, "me"),
        ] {
            let read = Session::from_address(address).unwrap();
            let session = read.session;
            assert!(read.files);
            assert_eq!(
                (session.protocol, session.port, &*session.user),
                (protocol, port, user)
            );
        }
    }

    #[test]
    fn ftp_has_its_own_rules() {
        let ftp = Session {
            protocol: Protocol::Ftps,
            auth: Auth::Key,
            user: String::new(),
            charset: Charset::Windows1250,
            save_password: true,
            ..session()
        };
        let checked = ftp.checked("21").unwrap();
        assert_eq!(
            (checked.auth, &*checked.user),
            (Auth::Password, "anonymous")
        );
        assert_eq!(checked.charset, Charset::Windows1250);
        assert!(checked.save_password);
        let text = toml::to_string(&checked).unwrap();
        assert!(text.contains("protocol = \"ftps\""), "{text}");
        assert!(text.contains("charset = \"windows-1250\""), "{text}");
        assert_eq!(toml::from_str::<Session>(&text).unwrap(), checked);
        let ssh = Session {
            protocol: Protocol::Ssh,
            user: "me".into(),
            ..ftp
        };
        assert_eq!(ssh.checked("22").unwrap().charset, Charset::Utf8);
    }

    #[test]
    fn start_folders_and_colours_belong_to_the_window_only() {
        let folders = Session {
            remote_folder: " /var/www\n ".into(),
            local_folder: "~/site".into(),
            color: Color::Red,
            ..session()
        };
        let checked = folders.checked("22").unwrap();
        assert_eq!(checked.remote_folder, "/var/www");
        let text = toml::to_string(&checked).unwrap();
        assert_eq!(toml::from_str::<Session>(&text).unwrap(), checked);
        let without = session().checked("22").unwrap();
        // One connection does for both, and an import takes them for one.
        assert!(checked.same_login(&without));
        assert!(checked.is_copy_of(&without));
        assert!(!checked.same_as(&without));
    }

    #[test]
    fn a_command_is_one_line_for_a_terminal() {
        let with = |protocol| Session {
            protocol,
            command: " cd /srv\r\nls\u{1b} ".into(),
            ..session()
        };
        let command = |protocol| with(protocol).checked("22").unwrap().command;
        assert_eq!(command(Protocol::Ssh), "cd /srvls");
        assert_eq!(command(Protocol::Sftp), "");
        assert_eq!(command(Protocol::Ftps), "");
    }

    #[test]
    fn bookmarks_are_tidied_up() {
        let bookmarks = ["/a", "", "/b", "/a", "/x\ny"].map(String::from);
        assert_eq!(sane_bookmarks(bookmarks.into()), ["/a", "/b"]);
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
