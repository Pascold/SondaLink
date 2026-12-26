//! The sessions of MobaXterm: an exported `.mxtsessions` file, or the same
//! lists in `MobaXterm.ini`. Its passwords are not read.
//!
//! Its makers do not document the format; this follows what others found
//! out by comparing files. They do not know how it writes down that an FTP
//! session encrypts, so SondaLink insists on TLS there.

use super::{Found, ImportError, JumpHost, Note, Reason};
use crate::files::name;
use crate::secrets::Secret;
use crate::session::{Auth, Protocol, Session};

/// Between the parts of a list, such as several jump hosts.
const LIST: &str = "__PIPE__";

pub fn read(text: &str) -> Result<Found, ImportError> {
    let mut found = Found::default();
    let mut in_list = false;
    let mut any = false;
    let mut folder = String::new();
    for line in text.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_list = section == "Bookmarks" || section.starts_with("Bookmarks_");
            any |= in_list;
            folder.clear();
            continue;
        }
        let Some((name, value)) = line.split_once('=').filter(|_| in_list) else {
            continue;
        };
        match name {
            "SubRep" => {
                let parts = value.split('\\').filter(|part| !part.is_empty());
                folder = parts.collect::<Vec<_>>().join(" / ");
            }
            "ImgNum" => {}
            _ => {
                read_session(&mut found, name, value, &folder);
            }
        }
    }
    match any {
        true => Ok(found),
        false => Err(ImportError::other_file("no [Bookmarks]")),
    }
}

/// The user of a session; an empty one is asked for. `[name]` stands for
/// saved credentials, which are not in this list.
fn user(text: &str) -> &str {
    match text {
        "<default>" => "",
        text if text.starts_with('[') => "",
        text => text,
    }
}

fn key_file(text: &str) -> String {
    text.replace("_CurrentDrive_", "C")
        .replace("_ProfileDir_", "~")
}

fn read_session(found: &mut Found, name: &str, value: &str, folder: &str) -> Option<String> {
    // `#icon#settings#terminal#…`, and the settings are parted by `%`.
    let settings: Vec<&str> = value.split('#').nth(2)?.split('%').collect();
    let get = |index: usize| settings.get(index).map_or("", |text| text.trim());
    let is_none = |text: &str| matches!(text, "" | "0" | "-1");
    let mut notes = Vec::new();
    let mut bookmarks = Vec::new();
    let (protocol, key) = match get(0) {
        "0" => (Protocol::Ssh, get(14)),
        "6" => {
            notes.push(Note::NeedsTls);
            (Protocol::Ftps, "")
        }
        "7" => {
            if !is_none(get(10)) {
                return found.skip(name, Reason::Proxy);
            }
            if get(6).starts_with('/') {
                bookmarks.push(name::escape(get(6).as_bytes()));
            }
            (Protocol::Sftp, get(9))
        }
        _ => return found.skip(name, Reason::Protocol),
    };
    let mut jump = String::new();
    if get(0) == "0" {
        let list = |index: usize| get(index).split(LIST).map(str::trim);
        let mut gates = Vec::new();
        for (number, host) in list(8).enumerate().filter(|(_, host)| !host.is_empty()) {
            let part = |index: usize| list(index).nth(number).unwrap_or_default();
            gates.push((host, part(9), part(10), part(15)));
        }
        match get(19) {
            // A proxy that is another SSH server.
            "6" => gates.insert(0, (get(20), get(21), get(22), "")),
            proxy if !is_none(proxy) => return found.skip(name, Reason::Proxy),
            _ => {}
        }
        for (host, port, login, key) in gates {
            let host = JumpHost {
                host,
                port,
                user: user(login),
                key_file: &key_file(key),
                folder,
            };
            match found.jump_host(host, &jump) {
                Some(id) => jump = id,
                None => return found.skip(name, Reason::Jump),
            }
        }
    }
    let session = Session {
        name: name.into(),
        folder: folder.into(),
        protocol,
        host: get(1).into(),
        user: user(get(3)).into(),
        auth: match key {
            "" => Auth::Password,
            _ => Auth::Key,
        },
        key_file: key_file(key),
        jump,
        bookmarks,
        ..Session::default()
    };
    let usual = protocol.usual_port().to_string();
    let port = match get(2) {
        port if is_none(port) => &*usual,
        port => port,
    };
    found.add(session, port, Secret::default(), notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "[Bookmarks]\r\n\
SubRep=\r\n\
ImgNum=42\r\n\
Deck=#109#0%192.168.137.40%22%deck%%-1%-1%%%%%0%0%0%%%-1%0%0%0%%1080%%0%0%1#MobaFont%10%0#0# #-1\r\n\
desktop=#91#4%10.0.0.9%3389%me#MobaFont%10#0# #-1\r\n\
[Bookmarks_1]\r\n\
SubRep=Firma\\\\Serwery\r\n\
ImgNum=41\r\n\
inner=; logout#109#0%10.0.0.5%2222%<default>%%-1%-1%%gate__PIPE__second%22__PIPE__2200%g__PIPE__%0%0%0%_ProfileDir_\\.ssh\\id%_CurrentDrive_:\\k.ppk__PIPE__%-1%0%0%0%%1080%#MobaFont#0# #-1\r\n\
twin= #109#0%10.0.0.6%22%u%%-1%-1%%gate%22%g%0%0%0%%_CurrentDrive_:\\k.ppk%-1%0%0%0%%1080%#MobaFont#0# #-1\r\n\
socks=#109#0%x%22%u%%-1%-1%%%%%0%0%0%%%-1%0%0%2%p%1080%#MobaFont#0# #-1\r\n\
files=#140#7%files.example.com%-1%[saved]%-1%-1%/srv/www%0%0%%0%%1080%%#MobaFont#0# #-1\r\n\
old=#130#6%ftp.example.com%21%ala%-1#MobaFont#0# #-1\r\n\
odd\r\n\
[Passwords]\r\n\
me@host=hunter2\r\n";

    #[test]
    fn an_exported_file() {
        let found = read(FILE).unwrap();
        let get = |name: &str| {
            let found = found.sessions.iter().find(|f| f.session.name == name);
            &found.unwrap_or_else(|| panic!("{name}")).session
        };
        let deck = get("Deck");
        assert_eq!((&*deck.host, &*deck.user), ("192.168.137.40", "deck"));
        assert_eq!((deck.port, deck.auth), (22, Auth::Password));

        let inner = get("inner");
        assert_eq!(inner.folder, "Firma / Serwery");
        assert_eq!((inner.port, &*inner.user), (2222, ""));
        assert_eq!(inner.key_file, r"~\.ssh\id");
        // The first gate is the one that is reached directly.
        let second = get("second");
        assert_eq!(inner.jump, second.id);
        assert_eq!(second.port, 2200);
        let gate = get("g@gate");
        assert_eq!(second.jump, gate.id);
        assert_eq!(gate.key_file, r"C:\k.ppk");
        // The same gate is there once.
        assert_eq!(get("twin").jump, gate.id);

        let files = get("files");
        assert_eq!((files.port, &*files.user), (22, ""));
        assert_eq!(files.protocol, Protocol::Sftp);
        assert_eq!(files.bookmarks, ["/srv/www"]);
        assert_eq!(get("old").protocol, Protocol::Ftps);
        assert_eq!(found.sessions.len(), 7);
        let reasons: Vec<_> = found.skipped.iter().map(|s| s.reason).collect();
        assert_eq!(reasons, [Reason::Protocol, Reason::Proxy]);
        assert!(!format!("{found:?}").contains("hunter2"));
    }

    #[test]
    fn other_files_are_refused() {
        assert!(read("").is_err());
        assert!(read("[Colors]\na=b").is_err());
        assert!(read("[Bookmarks]\nSubRep=").unwrap().sessions.is_empty());
    }
}
