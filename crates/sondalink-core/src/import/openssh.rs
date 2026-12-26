//! The hosts of an OpenSSH client configuration, usually `~/.ssh/config`.
//!
//! Every name of a `Host` line that is no pattern becomes a session, with
//! the values `ssh` would use for it: the first one that applies wins. The
//! commands such a file can name are never run.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use super::{login_of, read_file, text_of, tunnel, Found, ImportError, Machine, Note, Reason};
use crate::secrets::Secret;
use crate::session::{Auth, Session, Tunnel, TunnelKind};

const DEEPEST_INCLUDE: usize = 16;
const MOST_FILES: usize = 500;
const MOST_BLOCKS: usize = 20_000;

/// Keys `ssh` tries when none is named.
const USUAL_KEYS: [&str; 3] = ["id_ed25519", "id_ecdsa", "id_rsa"];

/// Values of which all count, not only the first.
const LISTS: [&str; 4] = [
    "identityfile",
    "localforward",
    "remoteforward",
    "dynamicforward",
];

pub fn read(file: &Path, machine: &Machine) -> Result<Found, ImportError> {
    let text = text_of(&read_file(file)?);
    let mut config = Config::default();
    config.parse(&text, &Vec::new(), machine, 0);
    let mut reader = Reader {
        aliases: config.aliases(),
        config,
        machine,
        found: Found::default(),
        made: HashMap::new(),
        active: Vec::new(),
    };
    for alias in reader.aliases.clone() {
        reader.take(&alias, "", "", None);
    }
    Ok(reader.found)
}

/// When the lines of a block count.
#[derive(Debug, Clone)]
enum Condition {
    /// The patterns of a `Host` line.
    Name(Vec<String>),
    /// The words of a `Match` line.
    Match(Vec<String>),
}

#[derive(Debug)]
struct Block {
    /// All of them have to hold.
    conditions: Vec<Condition>,
    /// Keywords in lower case, with the rest of their line.
    lines: Vec<(String, String)>,
}

#[derive(Debug, Default)]
struct Config {
    blocks: Vec<Block>,
    files: usize,
}

/// What applies to one host.
#[derive(Debug, Default)]
struct Values {
    first: BTreeMap<String, String>,
    lists: BTreeMap<String, Vec<String>>,
}

impl Values {
    /// The first word of a value, empty if there is none.
    fn word(&self, key: &str) -> String {
        let value = self.first.get(key).map(|value| words(value));
        value.and_then(|w| w.into_iter().next()).unwrap_or_default()
    }

    fn list(&self, key: &str) -> &[String] {
        self.lists.get(key).map_or(&[], Vec::as_slice)
    }
}

/// Splits a line into its keyword and the rest; `Key value` and
/// `Key=value` are the same.
fn split_line(line: &str) -> Option<(String, &str)> {
    let line = line.trim();
    if line.starts_with('#') {
        return None;
    }
    let end = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let (key, rest) = line.split_at(end);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim();
    Some((key.to_ascii_lowercase(), rest))
}

/// The words of a value. Quotes keep spaces, and `#` starts a comment.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for letter in text.chars() {
        match (letter, quote) {
            (letter, Some(open)) if letter == open => quote = None,
            (letter, Some(_)) => word.get_or_insert_default().push(letter),
            ('"' | '\'', None) => {
                quote = Some(letter);
                word.get_or_insert_default();
            }
            ('#', None) if word.is_none() => break,
            (letter, None) if letter.is_whitespace() => words.extend(word.take()),
            (letter, None) => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    words
}

/// True if `text` fits a pattern with `*` and `?`.
fn fits(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let (mut p, mut t) = (0, 0);
    // Where to go on when the last `*` has to take one more letter.
    let mut star: Option<(usize, usize)> = None;
    while let Some(letter) = text.get(t) {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p + 1, t));
                p += 1;
            }
            Some(c) if *c == '?' || c == letter => {
                p += 1;
                t += 1;
            }
            _ => match &mut star {
                Some((after, taken)) => {
                    *taken += 1;
                    (p, t) = (*after, *taken);
                }
                None => return false,
            },
        }
    }
    pattern
        .get(p..)
        .unwrap_or_default()
        .iter()
        .all(|c| *c == '*')
}

/// True if one of the patterns fits, and none of those with `!`.
fn any_fits<'a>(patterns: impl Iterator<Item = &'a str>, text: &str) -> bool {
    let mut any = false;
    for pattern in patterns {
        match pattern.strip_prefix('!') {
            Some(not) if fits(not, text) => return false,
            Some(_) => {}
            None => any |= fits(pattern, text),
        }
    }
    any
}

impl Condition {
    fn holds(&self, alias: &str, values: &Values, machine: &Machine) -> bool {
        let words = match self {
            Self::Name(patterns) => return any_fits(patterns.iter().map(|p| &**p), alias),
            Self::Match(words) => words,
        };
        let or = |value: String, other: &str| match value.is_empty() {
            true => other.to_owned(),
            false => value,
        };
        let mut words = words.iter();
        let mut any = false;
        while let Some(word) = words.next() {
            any = true;
            let word = word.to_ascii_lowercase();
            if word == "all" {
                continue;
            }
            let text = match &*word {
                "host" => or(values.word("hostname"), alias).replace("%h", alias),
                "originalhost" => alias.to_owned(),
                "user" => or(values.word("user"), &machine.user),
                "localuser" => machine.user.clone(),
                // `exec` would run a command, and the others depend on a
                // connection.
                _ => return false,
            };
            let holds = words
                .next()
                .is_some_and(|patterns| any_fits(patterns.split(','), &text));
            if !holds {
                return false;
            }
        }
        any
    }
}

impl Config {
    /// Adds the blocks of a file. `outer` is what has to hold for the
    /// `Include` line it comes from.
    fn parse(&mut self, text: &str, outer: &[Condition], machine: &Machine, depth: usize) {
        self.files += 1;
        let mut conditions = outer.to_vec();
        let mut lines = Vec::new();
        for (key, rest) in text.lines().filter_map(split_line) {
            if self.blocks.len() >= MOST_BLOCKS {
                break;
            }
            let next = match &*key {
                "host" => Some(Condition::Name(words(rest))),
                "match" => Some(Condition::Match(words(rest))),
                "include" => None,
                _ => {
                    lines.push((key, rest.to_owned()));
                    continue;
                }
            };
            self.blocks.push(Block {
                conditions: conditions.clone(),
                lines: std::mem::take(&mut lines),
            });
            match next {
                Some(condition) => {
                    conditions = outer.to_vec();
                    conditions.push(condition);
                }
                None => {
                    for file in words(rest).iter().flat_map(|path| included(path, machine)) {
                        if depth >= DEEPEST_INCLUDE || self.files >= MOST_FILES {
                            break;
                        }
                        // `ssh` goes on without files it cannot read, too.
                        if let Ok(bytes) = read_file(&file) {
                            self.parse(&text_of(&bytes), &conditions, machine, depth + 1);
                        }
                    }
                }
            }
        }
        self.blocks.push(Block { conditions, lines });
    }

    /// The names of `Host` lines that are no patterns, each once.
    fn aliases(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let names = self.blocks.iter().flat_map(|block| &block.conditions);
        names
            .filter_map(|condition| match condition {
                Condition::Name(names) => Some(names),
                Condition::Match(_) => None,
            })
            .flatten()
            .filter(|name| !name.contains(['*', '?', '!']))
            .filter(|name| seen.insert((*name).clone()))
            .cloned()
            .collect()
    }

    fn values(&self, alias: &str, machine: &Machine) -> Values {
        let mut values = Values::default();
        for block in &self.blocks {
            let holds = |c: &Condition| c.holds(alias, &values, machine);
            if !block.conditions.iter().all(holds) {
                continue;
            }
            for (key, value) in &block.lines {
                // Of these two the first one counts, whichever it is.
                let (key, value) = match &**key {
                    "proxyjump" => ("proxy", format!("jump {value}")),
                    "proxycommand" => ("proxy", format!("command {value}")),
                    key => (key, value.clone()),
                };
                if LISTS.contains(&key) {
                    values.lists.entry(key.into()).or_default().push(value);
                } else {
                    values.first.entry(key.into()).or_insert(value);
                }
            }
        }
        values
    }
}

/// The files an `Include` names; the last part can be a pattern.
fn included(path: &str, machine: &Machine) -> Vec<PathBuf> {
    // A file must not make this computer log in to a share.
    if path.starts_with("//") || path.starts_with(r"\\") {
        return Vec::new();
    }
    let Some(home) = &machine.home else {
        return Vec::new();
    };
    let path = match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => home.join(".ssh").join(path),
    };
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    if !name.contains(['*', '?']) {
        return vec![path];
    }
    let entries = path.parent().and_then(|folder| folder.read_dir().ok());
    let mut files: Vec<PathBuf> = entries
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let found = entry.file_name().to_string_lossy().into_owned();
            !found.starts_with('.') && fits(name, &found)
        })
        .map(|entry| entry.path())
        .collect();
    files.sort();
    files
}

/// Fills in `%h` and the like; `None` if there is one that is not known.
fn fill(text: &str, tokens: &[(char, &str)]) -> Option<String> {
    let mut out = String::new();
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        if letter != '%' {
            out.push(letter);
            continue;
        }
        match letters.next()? {
            '%' => out.push('%'),
            token => out.push_str(tokens.iter().find(|(name, _)| *name == token)?.1),
        }
    }
    Some(out)
}

/// The jump host a `ProxyCommand` stands for, as user, host and port:
/// `ssh -W %h:%p gate` and `ssh gate nc %h %p` were written before there
/// was `ProxyJump`.
fn jump_of(command: &str) -> Option<(String, String, String)> {
    let words = words(command);
    let mut words = words.iter().map(|word| &**word);
    let program = words.next()?.rsplit(['/', '\\']).next()?;
    if !matches!(program, "ssh" | "ssh.exe") {
        return None;
    }
    let (mut user, mut port, mut host) = (String::new(), String::new(), None);
    let mut forwards = false;
    let mut rest = Vec::new();
    while let Some(word) = words.next() {
        match word {
            _ if !rest.is_empty() => rest.push(word),
            "-q" | "-T" | "-a" | "-x" => {}
            "-W" => forwards = matches!(words.next()?, "%h:%p" | "[%h]:%p"),
            "-p" => port = words.next()?.into(),
            "-l" => user = words.next()?.into(),
            option if option.starts_with('-') => return None,
            word if host.is_none() => host = Some(word),
            word => rest.push(word),
        }
    }
    let netcat = matches!(rest[..], ["nc" | "netcat" | "ncat", .., "%h", "%p"]);
    if !(forwards && rest.is_empty() || netcat) {
        return None;
    }
    let (own_user, host, own_port) = login_of(host?);
    let or = |own: &str, other: String| match own {
        "" => other,
        own => own.to_owned(),
    };
    Some((or(own_user, user), host.into(), or(own_port, port)))
}

struct Reader<'a> {
    config: Config,
    aliases: Vec<String>,
    machine: &'a Machine,
    found: Found,
    /// The ids of the sessions so far, by alias, user, port and jump host.
    made: HashMap<(String, String, String, String), String>,
    /// The hosts whose jump hosts are being looked for.
    active: Vec<String>,
}

impl Reader<'_> {
    /// The id of the session for `alias`, made if there is none yet.
    /// `user` and `port` win over those of the file, and so does a jump
    /// host. `None` if it cannot be taken over.
    fn take(
        &mut self,
        alias: &str,
        user: &str,
        port: &str,
        jump: Option<String>,
    ) -> Option<String> {
        if self.active.len() > super::MOST_JUMPS || self.active.iter().any(|a| a == alias) {
            return None;
        }
        let values = self.config.values(alias, self.machine);
        let jump = match jump {
            Some(jump) => jump,
            None => {
                self.active.push(alias.into());
                let jump = self.jump(&values);
                self.active.pop();
                match jump {
                    Ok(jump) => jump,
                    Err(reason) => return self.found.skip(alias, reason),
                }
            }
        };
        let machine = self.machine;
        let or = |given: &str, own: String, usual: &str| match (given, &*own) {
            ("", "") => usual.to_owned(),
            ("", _) => own,
            (given, _) => given.to_owned(),
        };
        let own_user = fill(&values.word("user"), &[('u', &machine.user)]).unwrap_or_default();
        let own_user = or("", own_user, &machine.user);
        let own_port = or("", values.word("port"), "22");
        let user = or(user, own_user.clone(), "");
        let port = or(port, own_port.clone(), "");
        let key = (alias.to_owned(), user.clone(), port.clone(), jump.clone());
        if let Some(id) = self.made.get(&key) {
            return Some(id.clone());
        }
        let host = or("", values.word("hostname"), alias);
        let Some(host) = fill(&host, &[('h', alias)]) else {
            return self.found.skip(alias, Reason::Address);
        };
        let (auth, key_file) = self.login(&values, &host, &user);
        let (tunnels, left_out) = tunnels(&values);
        let own = user == own_user && port == own_port && self.aliases.iter().any(|a| a == alias);
        let session = Session {
            name: match own {
                true => alias.into(),
                false => format!("{user}@{alias}"),
            },
            host,
            user,
            auth,
            key_file,
            jump,
            tunnels,
            ..Session::default()
        };
        let notes = match left_out {
            true => vec![Note::TunnelsLeftOut],
            false => Vec::new(),
        };
        let id = self.found.add(session, &port, Secret::default(), notes)?;
        self.made.insert(key, id.clone());
        Some(id)
    }

    /// The id of the last jump host, empty for a direct connection.
    fn jump(&mut self, values: &Values) -> Result<String, Reason> {
        let proxy = values.first.get("proxy").map_or("", |value| value.trim());
        let (kind, value) = proxy.split_once(' ').unwrap_or((proxy, ""));
        let value = value.trim();
        if value.is_empty() || value.eq_ignore_ascii_case("none") {
            return Ok(String::new());
        }
        if kind == "command" {
            let (user, host, port) = jump_of(value).ok_or(Reason::Proxy)?;
            return self.take(&host, &user, &port, None).ok_or(Reason::Jump);
        }
        let hops = words(value).into_iter().next().unwrap_or_default();
        // The first one goes its own way, and every other one through the
        // one before it.
        let mut last = None;
        for hop in hops.split(',').take(super::MOST_JUMPS) {
            let hop = hop.trim().trim_start_matches("ssh://");
            let (user, host, port) = login_of(hop.trim_end_matches('/'));
            let host = host.trim_start_matches('[').trim_end_matches(']');
            let id = self.take(host, user, port, last).ok_or(Reason::Jump)?;
            last = Some(id);
        }
        Ok(last.unwrap_or_default())
    }

    fn login(&self, values: &Values, host: &str, user: &str) -> (Auth, String) {
        let preferred = values.word("preferredauthentications");
        match preferred.split(',').next() {
            Some("password") => return (Auth::Password, String::new()),
            Some("keyboard-interactive") => return (Auth::Interactive, String::new()),
            _ => {}
        }
        if values
            .word("pubkeyauthentication")
            .eq_ignore_ascii_case("no")
        {
            return (Auth::Password, String::new());
        }
        let home = self.machine.home.as_deref().unwrap_or(Path::new(""));
        let folder = home.display().to_string();
        let tokens = [
            ('d', &*folder),
            ('h', host),
            ('r', user),
            ('u', &*self.machine.user),
        ];
        let named: Vec<String> = values
            .list("identityfile")
            .iter()
            .filter_map(|value| words(value).into_iter().next())
            .filter(|file| !file.eq_ignore_ascii_case("none") && !file.contains("${"))
            .filter_map(|file| fill(&file, &tokens))
            .collect();
        let exists = |file: &&String| {
            // Asking for a share would log this computer in to it.
            let is_share = file.starts_with(r"\\") || file.starts_with("//");
            !is_share && home.join(file.strip_prefix("~/").unwrap_or(file)).is_file()
        };
        if let Some(file) = named.iter().find(exists).or(named.first()) {
            // A public key only says which key of the agent to use.
            return match file.ends_with(".pub") {
                true => (Auth::Agent, String::new()),
                false => (Auth::Key, file.clone()),
            };
        }
        let usual = USUAL_KEYS.iter().map(|name| format!("~/.ssh/{name}"));
        match usual.into_iter().find(|file| exists(&file)) {
            Some(file) => (Auth::Key, file),
            None => (Auth::Password, String::new()),
        }
    }
}

/// The tunnels of a host, and whether some were left out.
fn tunnels(values: &Values) -> (Vec<Tunnel>, bool) {
    let mut tunnels = Vec::new();
    let mut left_out = false;
    for (key, kind) in [
        ("localforward", TunnelKind::Local),
        ("remoteforward", TunnelKind::Remote),
        ("dynamicforward", TunnelKind::Socks),
    ] {
        for value in values.list(key) {
            let words = words(value);
            let word = |index: usize| words.get(index).map_or("", String::as_str);
            match tunnel(kind, word(0), word(1)) {
                Some(tunnel) => tunnels.push(tunnel),
                None => left_out = true,
            }
        }
    }
    (tunnels, left_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Home {
        dir: tempfile::TempDir,
    }

    impl Home {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(dir.path().join(".ssh/conf.d")).unwrap();
            Self { dir }
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.dir.path().join(".ssh").join(name), text).unwrap();
        }

        fn read(&self, text: &str) -> Found {
            self.write("config", text);
            let machine = Machine {
                home: Some(self.dir.path().into()),
                settings: None,
                user: "local".into(),
            };
            let place = super::super::Place::Path(self.dir.path().join(".ssh/config"));
            super::super::Source::OpenSsh
                .read(&place, &machine)
                .unwrap()
        }
    }

    fn get<'a>(found: &'a Found, name: &str) -> &'a Session {
        let session = found.sessions.iter().find(|f| f.session.name == name);
        &session
            .unwrap_or_else(|| panic!("{name}: {found:?}"))
            .session
    }

    #[test]
    fn the_first_value_that_applies_wins() {
        let home = Home::new();
        let found = home.read(
            "# mine\nUser=first\n\nHost web www !old\n  HostName %h.example.com\n  Port 2222\n\
             \tIdentityFile \"~/my keys/id\" # comment\n\
             Host old\nUser second\nHost *.lan 10.0.0.?\nHost *\n  Port 9\n  User third\n",
        );
        assert_eq!(found.sessions.len(), 3);
        let web = get(&found, "web");
        assert_eq!((&*web.host, web.port), ("web.example.com", 2222));
        assert_eq!(web.user, "first");
        assert_eq!((web.auth, &*web.key_file), (Auth::Key, "~/my keys/id"));
        assert_eq!(get(&found, "www").host, "www.example.com");
        let old = get(&found, "old");
        assert_eq!((&*old.host, old.port, &*old.user), ("old", 9, "first"));
        assert_eq!(old.auth, Auth::Password);
    }

    #[test]
    fn included_files_and_match_blocks() {
        let home = Home::new();
        home.write("conf.d/b", "Host two\n  User b\n");
        home.write("conf.d/a", "Host one\n  User a\n  Include ../config\n");
        home.write("conf.d/.hidden", "Host three\n");
        home.write("only", "User only\nHost never\n  Port 5\n");
        let found = home.read(
            "Include conf.d/* none\nHost x\n  Include only\n  Port 7\nHost y\n\
             Match originalhost y\n  User matched\nMatch exec \"touch /tmp/no\"\n  Port 8\n\
             Match host two,zwei\n  Port 9\nMatch all\n  Port 10\n",
        );
        assert_eq!(get(&found, "one").user, "a");
        assert_eq!(get(&found, "two").port, 9);
        let x = get(&found, "x");
        assert_eq!((&*x.user, x.port), ("only", 7));
        let y = get(&found, "y");
        assert_eq!((&*y.user, y.port), ("matched", 10));
        assert!(!found.sessions.iter().any(|f| f.session.name == "three"));
    }

    #[test]
    fn jump_hosts() {
        let home = Home::new();
        let found = home.read(
            "Host gate\n  HostName gate.example.com\n  User g\n\
             Host second\n  ProxyJump gate\n\
             Host inner\n  ProxyJump gate,second\n\
             Host foreign\n  ProxyJump ssh://u@other.example.com:2200\n\
             Host classic\n  ProxyCommand ssh -q -W %h:%p gate\n\
             Host netcat\n  ProxyCommand /usr/bin/ssh g@gate nc -w 5 %h %p\n\
             Host free\n  ProxyCommand none\n  ProxyJump gate\n\
             Host odd\n  ProxyCommand corkscrew proxy 80 %h %p\n\
             Host circle\n  ProxyJump square\nHost square\n  ProxyJump circle\n",
        );
        let gate = get(&found, "gate").id.clone();
        for name in ["second", "classic", "netcat"] {
            assert_eq!(get(&found, name).jump, gate, "{name}");
        }
        assert_eq!(get(&found, "inner").jump, get(&found, "second").id);
        assert_eq!(get(&found, "free").jump, "");
        let other = get(&found, "u@other.example.com");
        assert_eq!(get(&found, "foreign").jump, other.id);
        assert_eq!((&*other.host, other.port), ("other.example.com", 2200));
        assert_eq!(found.sessions.len(), 8);
        let reason = |name: &str| {
            found
                .skipped
                .iter()
                .find(|s| s.name == name)
                .unwrap()
                .reason
        };
        assert_eq!(reason("odd"), Reason::Proxy);
        assert_eq!(reason("circle"), Reason::Jump);
        assert_eq!(reason("square"), Reason::Jump);
    }

    #[test]
    fn keys_agents_and_tunnels() {
        let home = Home::new();
        home.write("id_ecdsa", "key");
        home.write("there", "key");
        let found = home.read(
            "Host usual\nHost agent\n  IdentityFile ~/.ssh/work.pub\n\
             Host several\n  IdentityFile ~/.ssh/gone\n  IdentityFile %d/.ssh/there\n\
             Host typed\n  PubkeyAuthentication no\n\
             Host codes\n  PreferredAuthentications keyboard-interactive,password\n\
             Host tunnels\n  LocalForward 8080 localhost:80\n  DynamicForward *:1080\n\
             \x20 RemoteForward 127.0.0.1:9000 [::1]:90\n  RemoteForward 1081\n",
        );
        let usual = get(&found, "usual");
        assert_eq!(
            (usual.auth, &*usual.key_file),
            (Auth::Key, "~/.ssh/id_ecdsa")
        );
        assert_eq!(get(&found, "agent").auth, Auth::Agent);
        assert!(get(&found, "several").key_file.ends_with(".ssh/there"));
        assert_eq!(get(&found, "typed").auth, Auth::Password);
        assert_eq!(get(&found, "codes").auth, Auth::Interactive);
        let tunnels = &get(&found, "tunnels").tunnels;
        let listens: Vec<_> = tunnels
            .iter()
            .map(|t| (t.kind, &*t.listen, t.port))
            .collect();
        assert_eq!(
            listens,
            [
                (TunnelKind::Local, "127.0.0.1", 8080),
                (TunnelKind::Remote, "127.0.0.1", 9000),
                (TunnelKind::Socks, "0.0.0.0", 1080),
            ]
        );
        let notes = |name: &str| {
            let found = found.sessions.iter().find(|f| f.session.name == name);
            found.unwrap().notes.clone()
        };
        assert_eq!(notes("tunnels"), [Note::TunnelsLeftOut]);
        assert!(notes("usual").is_empty());
    }

    #[test]
    fn patterns() {
        for (pattern, text, holds) in [
            ("*", "", true),
            ("*.lan", "a.LAN", true),
            ("a*b*c", "axxbyybzc", true),
            ("a*b", "axc", false),
            ("10.0.0.?", "10.0.0.12", false),
            ("a", "ab", false),
        ] {
            assert_eq!(fits(pattern, text), holds, "{pattern} {text}");
        }
        // This takes no time.
        assert!(!fits(&"a*".repeat(200), &"a".repeat(150)));
    }

    #[test]
    fn shares_are_not_included() {
        let machine = Machine {
            home: Some("/home/me".into()),
            ..Machine::default()
        };
        assert!(included(r"\\evil\share\config", &machine).is_empty());
        assert!(included("//evil/share/config", &machine).is_empty());
        assert_eq!(included("x", &machine).len(), 1);
    }
}
