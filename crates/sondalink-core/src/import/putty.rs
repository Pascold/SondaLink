//! The saved sessions of PuTTY: the registry on Windows, and a folder with
//! a file for every session elsewhere. Both have the same values.

use std::collections::BTreeMap;
use std::path::Path;

use super::{read_file, text_of, tunnel, Found, ImportError, JumpHost, Note, Reason};
use crate::secrets::Secret;
use crate::session::{Auth, Session, TunnelKind};

pub const REGISTRY_KEY: &str = r"Software\SimonTatham\PuTTY\Sessions";

/// The template of new sessions, not a session itself.
const DEFAULTS: &str = "Default Settings";

/// `ProxyMethod` of a connection through the port forwarding of another
/// SSH server.
const SSH_PROXY: &str = "6";

type Values = BTreeMap<String, String>;

#[cfg(windows)]
pub fn in_registry() -> bool {
    windows_registry::CURRENT_USER
        .open(REGISTRY_KEY)
        .and_then(|key| Ok(key.keys()?.any(|name| decode(&name) != DEFAULTS)))
        .unwrap_or(false)
}

#[cfg(not(windows))]
pub fn in_registry() -> bool {
    false
}

#[cfg(windows)]
pub fn read_registry() -> Result<Found, ImportError> {
    read_key(REGISTRY_KEY)
}

#[cfg(not(windows))]
pub fn read_registry() -> Result<Found, ImportError> {
    Err(ImportError::unreadable("no registry"))
}

#[cfg(windows)]
fn read_key(path: &str) -> Result<Found, ImportError> {
    let key = windows_registry::CURRENT_USER
        .open(path)
        .map_err(ImportError::unreadable)?;
    let mut sessions = Vec::new();
    for name in key.keys().map_err(ImportError::unreadable)? {
        let Ok(session) = key.open(&name) else {
            continue;
        };
        // Only what is needed: there are proxy passwords among the rest.
        let values = VALUES.iter().filter_map(|value| {
            let read = session
                .get_string(value)
                .or_else(|_| session.get_u32(value).map(|number| number.to_string()));
            Some(((*value).to_owned(), read.ok()?))
        });
        sessions.push((decode(&name), values.collect()));
    }
    Ok(convert(&sessions))
}

/// The values a session is made of.
const VALUES: [&str; 10] = [
    "HostName",
    "PortNumber",
    "Protocol",
    "UserName",
    "PublicKeyFile",
    "PortForwardings",
    "ProxyMethod",
    "ProxyHost",
    "ProxyPort",
    "ProxyUsername",
];

pub fn read_folder(folder: &Path) -> Result<Found, ImportError> {
    let mut sessions = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(ImportError::unreadable)? {
        let entry = entry.map_err(ImportError::unreadable)?;
        if !entry.path().is_file() {
            continue;
        }
        let text = text_of(&read_file(&entry.path())?);
        let values = text
            .lines()
            .filter_map(|line| line.split_once('='))
            .filter(|(name, _)| VALUES.contains(name))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        sessions.push((decode(&entry.file_name().to_string_lossy()), values));
    }
    sessions.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(convert(&sessions))
}

/// The name of a session from its key or file, where odd bytes are `%20`
/// and the like.
fn decode(name: &str) -> String {
    text_of(&crate::session::decode_percent(name))
}

fn convert(sessions: &[(String, Values)]) -> Found {
    let mut found = Found::default();
    // The ids of those taken over, by name; a proxy can be one of them.
    let mut ids: BTreeMap<&str, String> = BTreeMap::new();
    let mut proxies = Vec::new();
    for (name, values) in sessions {
        let get = |value: &str| values.get(value).map_or("", |text| text.trim());
        if name == DEFAULTS || get("HostName").is_empty() {
            continue;
        }
        if !matches!(get("Protocol"), "ssh" | "") {
            found.skip::<()>(name, Reason::Protocol);
            continue;
        }
        if !matches!(get("ProxyMethod"), "" | "0" | SSH_PROXY) {
            found.skip::<()>(name, Reason::Proxy);
            continue;
        }
        // The host can be typed as `user@host`, which wins.
        let (host_user, host) = get("HostName")
            .rsplit_once('@')
            .unwrap_or(("", get("HostName")));
        let (tunnels, left_out) = tunnels(get("PortForwardings"));
        let session = Session {
            name: name.clone(),
            host: host.into(),
            user: match host_user {
                "" => get("UserName").into(),
                user => user.into(),
            },
            auth: match get("PublicKeyFile") {
                "" => Auth::Password,
                _ => Auth::Key,
            },
            key_file: get("PublicKeyFile").into(),
            tunnels,
            ..Session::default()
        };
        let port = match get("PortNumber") {
            "" => "22",
            port => port,
        };
        let notes = match left_out {
            true => vec![Note::TunnelsLeftOut],
            false => Vec::new(),
        };
        let Some(id) = found.add(session, port, Secret::default(), notes) else {
            continue;
        };
        if get("ProxyMethod") == SSH_PROXY {
            proxies.push((id.clone(), values));
        }
        ids.insert(name, id);
    }
    for (id, values) in proxies {
        let get = |value: &str| values.get(value).map_or("", |text| text.trim());
        let jump = match ids.get(get("ProxyHost")) {
            Some(jump) => jump.clone(),
            None => {
                let host = JumpHost {
                    host: get("ProxyHost"),
                    port: get("ProxyPort"),
                    user: get("ProxyUsername"),
                    ..JumpHost::default()
                };
                // Without it, an id nothing has: the session is lost too.
                let made = found.jump_host(host, "");
                made.unwrap_or_else(|| "gone".into())
            }
        };
        found.set_jump(&id, jump);
    }
    found
}

/// Reads `L8080=host:80,4R127.0.0.1:9000=host:90,D1080=`, and tells
/// whether some were left out.
fn tunnels(text: &str) -> (Vec<crate::session::Tunnel>, bool) {
    let mut tunnels = Vec::new();
    let mut left_out = false;
    for (from, to) in pairs(text) {
        let from = from.trim_start_matches(['4', '6', 'A']);
        let made = match (from.split_at_checked(1), &*to) {
            (Some(("D", listen)), _) | (Some(("L", listen)), "D") => {
                tunnel(TunnelKind::Socks, listen, "")
            }
            (Some(("L", listen)), to) => tunnel(TunnelKind::Local, listen, to),
            (Some(("R", listen)), to) => tunnel(TunnelKind::Remote, listen, to),
            _ => None,
        };
        match made {
            Some(tunnel) => tunnels.push(tunnel),
            None => left_out = true,
        }
    }
    (tunnels, left_out)
}

/// Splits `a=b,c=d`, where a backslash keeps the next letter as it is.
fn pairs(text: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let mut pair = (String::new(), None::<String>);
    let mut letters = text.chars();
    loop {
        let letter = letters.next();
        match (letter, &mut pair.1) {
            (None | Some(','), _) => {
                let (from, to) = std::mem::take(&mut pair);
                if !from.is_empty() {
                    pairs.push((from, to.unwrap_or_default()));
                }
                if letter.is_none() {
                    return pairs;
                }
            }
            (Some('='), to @ None) => *to = Some(String::new()),
            (Some(letter), to) => {
                let letter = match letter {
                    '\\' => letters.next().unwrap_or(letter),
                    letter => letter,
                };
                to.as_mut().unwrap_or(&mut pair.0).push(letter);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSIONS: [(&str, &str); 8] = [
        ("Default%20Settings", "HostName=default"),
        (
            "Mój%20serwer",
            "HostName=me@example.com\nPortNumber=2222\nProtocol=ssh\nUserName=other\n\
             PublicKeyFile=/home/me/a.ppk\nPortForwardings=L8080=localhost:80,\
             4R9000=[\\:\\:1]:90,D1080=,L5\\=x=y\nProxyPassword=hunter2",
        ),
        ("console", "HostName=COM1\nProtocol=serial"),
        ("empty", "Protocol=ssh"),
        (
            "inner",
            "HostName=10.0.0.1\nProtocol=ssh\nProxyMethod=6\nProxyHost=Mój serwer",
        ),
        (
            "other",
            "HostName=10.0.0.2\nUserName=u\nProxyMethod=6\nProxyHost=gate\nProxyPort=2200\n\
             ProxyUsername=g",
        ),
        ("socks", "HostName=x\nProxyMethod=2\nProxyHost=y"),
        ("web", "HostName=y\nProtocol=raw"),
    ];

    fn check(found: &Found) {
        let get = |name: &str| {
            let found = found.sessions.iter().find(|f| f.session.name == name);
            found.unwrap_or_else(|| panic!("{name}"))
        };
        let mine = get("Mój serwer");
        assert_eq!(
            (&*mine.session.user, &*mine.session.host, mine.session.port),
            ("me", "example.com", 2222)
        );
        assert_eq!(mine.session.auth, Auth::Key);
        let tunnels = &mine.session.tunnels;
        assert_eq!(tunnels.len(), 3);
        assert_eq!((&*tunnels[1].host, tunnels[1].host_port), ("::1", 90));
        assert_eq!(tunnels[2].kind, TunnelKind::Socks);
        assert_eq!(mine.notes, [Note::TunnelsLeftOut]);
        assert_eq!(get("inner").session.jump, mine.session.id);
        assert_eq!(get("inner").session.user, "");
        assert_eq!(get("other").session.jump, get("g@gate").session.id);
        assert_eq!(get("g@gate").session.port, 2200);
        assert_eq!(found.sessions.len(), 4);
        let reasons: Vec<_> = found.skipped.iter().map(|s| s.reason).collect();
        assert_eq!(reasons, [Reason::Protocol, Reason::Proxy, Reason::Protocol]);
        assert!(!format!("{found:?}").contains("hunter2"));
    }

    #[test]
    fn a_folder_of_sessions() {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in SESSIONS {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        check(&read_folder(dir.path()).unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn a_registry_key() {
        let path = format!(r"Software\SondaLink-test-{}", std::process::id());
        let root = windows_registry::CURRENT_USER.create(&path).unwrap();
        for (name, text) in SESSIONS {
            let key = root.create(name).unwrap();
            for (name, value) in text.lines().filter_map(|line| line.split_once('=')) {
                match value.parse::<u32>() {
                    Ok(number) => key.set_u32(name, number).unwrap(),
                    Err(_) => key.set_string(name, value).unwrap(),
                }
            }
        }
        let found = read_key(&path);
        windows_registry::CURRENT_USER.remove_tree(&path).unwrap();
        check(&found.unwrap());
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_folder(&dir.path().join("none")).is_err());
    }
}
