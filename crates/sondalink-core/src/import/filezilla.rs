//! The site manager of FileZilla: `sitemanager.xml`, or the file its export
//! writes.

use base64ct::{Base64, Encoding};
use roxmltree::Node;
use zeroize::Zeroizing;

use super::{Found, ImportError, Note, Reason};
use crate::files::name;
use crate::secrets::Secret;
use crate::session::{Auth, Charset, Protocol, Session};

/// Folders within folders; more is no list a person made.
const DEEPEST: usize = 32;
const MOST_NODES: u32 = 1_000_000;

pub fn read(bytes: &[u8]) -> Result<Found, ImportError> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(ImportError::other_file)?;
    let options = roxmltree::ParsingOptions {
        nodes_limit: MOST_NODES,
        ..Default::default()
    };
    // The message of the parser could quote the file.
    let document = roxmltree::Document::parse_with_options(text, options)
        .map_err(|error| ImportError::other_file(format!("XML, {}", error.pos())))?;
    let root = document.root_element();
    let servers = match root.has_tag_name("Servers") {
        true => Some(root),
        false => child(root, "Servers"),
    };
    let Some(servers) = servers else {
        return Err(ImportError::other_file("no <Servers>"));
    };
    let mut found = Found::default();
    read_folder(&mut found, servers, "", 0);
    Ok(found)
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|child| child.has_tag_name(name))
}

fn text<'a>(node: Node<'a, '_>, name: &str) -> &'a str {
    child(node, name)
        .and_then(|child| child.text())
        .unwrap_or_default()
        .trim()
}

fn read_folder(found: &mut Found, folder: Node, name: &str, depth: usize) {
    for node in folder.children() {
        if node.has_tag_name("Server") {
            read_server(found, node, name);
        } else if node.has_tag_name("Folder") && depth < DEEPEST {
            // Its name is the text beside the servers in it.
            let own = node.text().unwrap_or_default().trim();
            let inner = match (name, own) {
                ("", own) => own.to_owned(),
                (name, "") => name.to_owned(),
                (name, own) => format!("{name} / {own}"),
            };
            read_folder(found, node, &inner, depth + 1);
        }
    }
}

fn read_server(found: &mut Found, node: Node, folder: &str) -> Option<String> {
    let host = text(node, "Host");
    // Old versions have the name as text of the server itself.
    let name = match (text(node, "Name"), node.text().unwrap_or_default().trim()) {
        ("", "") => host,
        ("", own) => own,
        (name, _) => name,
    };
    let mut notes = Vec::new();
    let protocol = match text(node, "Protocol") {
        // FTP that encrypts if the server can.
        "" | "0" => {
            notes.push(Note::NeedsTls);
            Protocol::Ftps
        }
        "1" => Protocol::Sftp,
        "3" => Protocol::FtpsImplicit,
        "4" => Protocol::Ftps,
        "6" => Protocol::Ftp,
        _ => return found.skip(name, Reason::Protocol),
    };
    let logon = text(node, "Logontype");
    let auth = match logon {
        "3" => Auth::Interactive,
        "5" => Auth::Key,
        _ => Auth::Password,
    };
    let mut password = Secret::default();
    // 1 is a saved password, 4 one with an account besides.
    if matches!(logon, "1" | "4") {
        if let Some(pass) = child(node, "Pass") {
            match read_password(pass) {
                Some(read) => password = read,
                None => notes.push(Note::PasswordLocked),
            }
        }
    }
    let charset = match text(node, "EncodingType") {
        "Custom" => match &*text(node, "CustomEncoding").to_ascii_lowercase() {
            "windows-1250" | "cp1250" => Charset::Windows1250,
            "iso-8859-2" | "iso8859-2" | "latin2" => Charset::Iso88592,
            _ => Charset::Utf8,
        },
        _ => Charset::Utf8,
    };
    let bookmarks = std::iter::once(node)
        .chain(node.children().filter(|n| n.has_tag_name("Bookmark")))
        .filter_map(|place| remote_folder(text(place, "RemoteDir")))
        .collect();
    let session = Session {
        name: name.into(),
        folder: folder.into(),
        protocol,
        host: host.into(),
        user: match logon {
            "0" => String::new(),
            _ => text(node, "User").into(),
        },
        auth,
        key_file: text(node, "Keyfile").into(),
        charset,
        bookmarks,
        ..Session::default()
    };
    let usual = protocol.usual_port().to_string();
    let port = match text(node, "Port") {
        "" | "0" => &*usual,
        port => port,
    };
    found.add(session, port, password, notes)
}

/// The password of a `<Pass>`, `None` if it is locked with a master
/// password or damaged.
fn read_password(pass: Node) -> Option<Secret> {
    let text = pass.text().unwrap_or_default();
    match pass.attribute("encoding") {
        None => Some(text.into()),
        Some("base64") => {
            let bytes = Zeroizing::new(Base64::decode_vec(text.trim()).ok()?);
            Some(std::str::from_utf8(&bytes).ok()?.into())
        }
        Some(_) => None,
    }
}

/// Reads a folder written as `1 0 3 var 3 www`: the kind (1 is Unix), the
/// length of a prefix, which Unix paths do not have, and every name after
/// its length.
fn remote_folder(text: &str) -> Option<String> {
    let mut rest = text.strip_prefix("1 0")?;
    let mut path = String::new();
    while !rest.is_empty() {
        let (length, after) = rest.strip_prefix(' ')?.split_once(' ')?;
        let length: usize = length.parse().ok()?;
        let end = after
            .char_indices()
            .map(|(at, _)| at)
            .chain([after.len()])
            .nth(length)?;
        let (segment, next) = after.split_at(end);
        if !name::is_plain(segment) {
            return None;
        }
        path.push('/');
        path.push_str(&name::escape(segment.as_bytes()));
        rest = next;
    }
    (!path.is_empty()).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<FileZilla3 version="3.69.5" platform="windows">
  <Servers>
    <Server>
      <Host>ftp.example.com</Host><Port>21</Port><Protocol>0</Protocol><Type>0</Type>
      <User>ala</User><Pass encoding="base64">emHFvMOzxYLEhw==</Pass><Logontype>1</Logontype>
      <EncodingType>Custom</EncodingType><CustomEncoding>windows-1250</CustomEncoding>
      <Name>Sklep &amp; blog</Name>
      <RemoteDir>1 0 3 var 6 www żó</RemoteDir>
      <Bookmark><Name>x</Name><RemoteDir>1 0 3 log</RemoteDir></Bookmark>
    </Server>
    <Folder expanded="1">Firma
      <Folder expanded="0">Klienci
        <Server>
          <Host>10.0.0.5</Host><Port>2222</Port><Protocol>1</Protocol>
          <User>root</User><Keyfile>C:\keys\a.ppk</Keyfile><Logontype>5</Logontype><Name>key</Name>
        </Server>
      </Folder>
      <Server>
        <Host>b</Host><Port>0</Port><Protocol>3</Protocol><Logontype>0</Logontype><Name>anon</Name>
      </Server>
      <Server>
        <Host>c</Host><Protocol>6</Protocol><User>u</User>
        <Pass encoding="crypt" pubkey="AA">c2VjcmV0</Pass><Logontype>1</Logontype><Name>locked</Name>
      </Server>
      <Server><Host>s3.amazonaws.com</Host><Protocol>7</Protocol><Name>bucket</Name></Server>
      <Server><Protocol>1</Protocol><Name>no host</Name></Server>
    </Folder>
  </Servers>
</FileZilla3>"#;

    #[test]
    fn a_site_manager() {
        let found = read(FILE.as_bytes()).unwrap();
        let [shop, key, anonymous, locked] = &found.sessions[..] else {
            panic!("{found:?}");
        };
        assert_eq!(shop.session.name, "Sklep & blog");
        assert_eq!(shop.session.protocol, Protocol::Ftps);
        assert_eq!(shop.session.charset, Charset::Windows1250);
        assert_eq!(shop.session.bookmarks, ["/var/www żó", "/log"]);
        assert_eq!(shop.password.expose(), "zażółć");
        assert_eq!(shop.notes, [Note::NeedsTls]);
        assert_eq!(key.session.folder, "Firma / Klienci");
        assert_eq!((key.session.auth, key.session.port), (Auth::Key, 2222));
        assert_eq!(key.session.key_file, r"C:\keys\a.ppk");
        assert_eq!(anonymous.session.protocol, Protocol::FtpsImplicit);
        assert_eq!(anonymous.session.port, 990);
        assert_eq!(anonymous.session.user, "anonymous");
        assert!(locked.password.is_empty());
        assert_eq!(locked.notes, [Note::PasswordLocked]);
        let reasons: Vec<_> = found.skipped.iter().map(|s| s.reason).collect();
        assert_eq!(reasons, [Reason::Protocol, Reason::Address]);
    }

    #[test]
    fn other_files_are_refused_without_quoting_them() {
        for text in ["", "hello", "<a/>", "<FileZilla3><Pass>hunter2</Servers>"] {
            let error = read(text.as_bytes()).unwrap_err();
            assert_eq!(error.key, "import.error_other_file");
            assert!(!error.details.contains("hunter2"), "{error:?}");
        }
        assert!(read(b"<a>\xff</a>").is_err());
        // Entities could blow up in memory.
        let bomb = "<!DOCTYPE a [<!ENTITY b \"bb\">]><FileZilla3><Servers/></FileZilla3>";
        assert!(read(bomb.as_bytes()).is_err());
    }

    #[test]
    fn deep_folders_do_not_overflow() {
        let depth = 20_000;
        let text = format!(
            "<Servers>{}{}</Servers>",
            "<Folder>".repeat(depth),
            "</Folder>".repeat(depth)
        );
        // An error is fine, a crash is not.
        let _ = read(text.as_bytes());
    }

    #[test]
    fn folders_of_the_server() {
        assert_eq!(remote_folder("1 0 1 a"), Some("/a".into()));
        for wrong in [
            "",
            "1 0",
            "3 0 1 a",
            "1 2 C: 1 a",
            "1 0 9 a",
            "1 0 2 ..",
            "1 0 x",
        ] {
            assert_eq!(remote_folder(wrong), None, "{wrong}");
        }
    }
}
