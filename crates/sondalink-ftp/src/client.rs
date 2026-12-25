//! One connection that is logged in: the commands and what the server is
//! able to do.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sondalink_core::files::name::is_plain;
use sondalink_core::files::{Entry, FileError, FileErrorKind, Kind, Meta, Start};
use sondalink_core::reach::dial;
use sondalink_core::session::Charset;
use suppaftp::tokio::{AsyncRustlsFtpStream, AsyncRustlsStream, TransferStream};
use suppaftp::types::FileType;
use suppaftp::{Encoding as _, FtpError, FtpResult, Mode, Status};
use tokio::io::AsyncReadExt as _;

use crate::error::{text, Fault, NoData};
use crate::listing::{human, machine, stamp, to_stamp, Line};
use crate::text::Letters;

/// How long the server may take for an answer, or for the next piece of a
/// file.
pub(crate) const ANSWER_LIMIT: Duration = Duration::from_secs(60);
/// The same for things a server may not know and be silent about.
const SHORT_LIMIT: Duration = Duration::from_secs(15);
/// The end of an upload: a server may still have to write it to a slow
/// disk.
pub(crate) const FINISH_LIMIT: Duration = Duration::from_secs(180);
/// The longest list of a folder taken from a server, about a million
/// files.
const LONGEST_LIST: usize = 128 * 1024 * 1024;
/// How long the list of a folder is good enough to look for a name that
/// `SIZE` did not find.
const LIST_LIFE: Duration = Duration::from_secs(10);

pub(crate) type Data = TransferStream<AsyncRustlsStream>;

/// How the server tells where to connect to for data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Passive {
    /// `EPSV`, but it has not worked yet.
    Untried,
    /// `EPSV` works.
    New,
    /// `PASV`.
    Old,
}

/// Whether `LIST -a` shows hidden files, or fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hidden {
    Untried,
    Shown,
    Not,
}

/// What the server said it can do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Features {
    mlsd: bool,
    mfmt: bool,
    utf8: bool,
}

/// The list of a folder, read a moment ago.
struct Seen {
    folder: String,
    at: Instant,
    lines: Vec<Line>,
}

pub(crate) struct Client {
    stream: AsyncRustlsFtpStream,
    letters: Letters,
    passive: Passive,
    /// The last command came as far as connecting for the data.
    dialed: Arc<AtomicBool>,
    features: Features,
    hidden: Hidden,
    /// `SIZE` and `MDTM` work, as far as known.
    size: bool,
    date: bool,
    /// How far the clock in lists is from UTC, in seconds.
    zone: Option<i64>,
    /// Its `MLSD` tells links from folders.
    tells_links: bool,
    pub chmod: bool,
    pub home: String,
    folder: String,
    seen: Option<Seen>,
    /// When it was used last.
    pub used: Instant,
}

/// Waits for the answer to a command.
/// How long to wait, in milliseconds, for a server without a free port.
const PORT_WAITS: [u64; 6] = [50, 100, 250, 500, 1000, 2000];

async fn answer<T>(
    limit: Duration,
    work: impl std::future::Future<Output = FtpResult<T>>,
) -> Result<T, Fault> {
    match tokio::time::timeout(limit, work).await {
        Ok(result) => result.map_err(Fault::from),
        Err(_) => Err(Fault::silent()),
    }
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(0))
}

/// The folder and the name of a path.
fn split(path: &str) -> Option<(&str, &str)> {
    let (folder, name) = path.rsplit_once('/')?;
    let folder = if folder.is_empty() { "/" } else { folder };
    (!name.is_empty()).then_some((folder, name))
}

fn below(folder: &str, name: &str) -> String {
    match folder.ends_with('/') {
        true => format!("{folder}{name}"),
        false => format!("{folder}/{name}"),
    }
}

fn features(reply: &str) -> Features {
    let mut features = Features::default();
    for line in reply.lines() {
        let word = line.split_whitespace().next().unwrap_or_default();
        match &*word.to_ascii_uppercase() {
            // `MLST` stands for both.
            "MLST" | "MLSD" => features.mlsd = true,
            "MFMT" => features.mfmt = true,
            "UTF8" => features.utf8 = true,
            _ => {}
        }
    }
    features
}

/// The path in `257 "/a ""b"""`, whose quotes are written twice.
fn quoted(reply: &str) -> Option<String> {
    let (_, rest) = reply.split_once('"')?;
    let (path, _) = rest.rsplit_once('"')?;
    Some(path.replace("\"\"", "\""))
}

fn folder_meta() -> Meta {
    Meta {
        kind: Kind::Folder,
        size: None,
        modified: None,
        mode: None,
    }
}

impl Client {
    /// Gets to know a server that let the user in.
    pub async fn new(
        mut stream: AsyncRustlsFtpStream,
        charset: Charset,
        bulk: bool,
    ) -> Result<Self, Fault> {
        let dialed = Arc::new(AtomicBool::new(false));
        let dials = dialed.clone();
        stream = stream.passive_stream_builder(move |address| {
            dials.store(true, Ordering::Relaxed);
            Box::pin(async move {
                dial(address, bulk)
                    .await
                    .map_err(|error| FtpError::ConnectionError(io::Error::other(NoData(error))))
            })
        });
        // Behind NAT many servers give an address only they can reach.
        stream.set_passive_nat_workaround(true);
        let mut client = Self {
            stream,
            letters: Letters(charset),
            passive: Passive::Untried,
            dialed,
            features: Features::default(),
            hidden: Hidden::Untried,
            size: true,
            date: true,
            zone: None,
            tells_links: false,
            chmod: false,
            home: "/".into(),
            folder: String::new(),
            seen: None,
            used: Instant::now(),
        };
        client.features = match client.anything("FEAT").await {
            Ok(reply) => features(&reply),
            Err(fault) if fault.lost.is_some() => return Err(fault),
            Err(_) => Features::default(),
        };
        if client.features.utf8 && charset == Charset::Utf8 {
            // Some servers start with another set.
            client.optional("OPTS UTF8 ON").await?;
        }
        answer(ANSWER_LIMIT, client.stream.transfer_type(FileType::Binary)).await?;
        let system = client.optional("SYST").await?.unwrap_or_default();
        client.chmod = system.to_ascii_uppercase().contains("UNIX");
        if let Some(home) = client.current().await? {
            client.home = home;
        }
        Ok(client)
    }

    /// Sends a command and takes any answer.
    async fn anything(&mut self, command: &str) -> Result<String, Fault> {
        // No answer is expected, so each one comes as a surprise, with its
        // whole text. The library reads only the first line of some.
        let sent = self.stream.custom_command(command, &[]);
        match tokio::time::timeout(SHORT_LIMIT, sent).await {
            Ok(Ok(response)) => Ok(text(&response)),
            Ok(Err(FtpError::UnexpectedResponse(r))) if r.status != Status::NotAvailable => {
                match r.status.code() {
                    400.. => Err(FtpError::UnexpectedResponse(r).into()),
                    _ => Ok(self.letters.decode(&r.body).trim().to_owned()),
                }
            }
            Ok(Err(error)) => Err(error.into()),
            Err(_) => Err(Fault::silent()),
        }
    }

    /// Sends a command the server need not know. Fails only if the
    /// connection does.
    async fn optional(&mut self, command: &str) -> Result<Option<String>, Fault> {
        match self.anything(command).await {
            Ok(reply) => Ok(Some(reply)),
            Err(fault) if fault.lost.is_some() => Err(fault),
            Err(_) => Ok(None),
        }
    }

    async fn command(&mut self, command: String, good: &[Status]) -> Result<String, Fault> {
        self.used = Instant::now();
        let response = answer(ANSWER_LIMIT, self.stream.custom_command(command, good)).await?;
        Ok(text(&response))
    }

    /// The folder commands work in, with all links resolved on most
    /// servers.
    async fn current(&mut self) -> Result<Option<String>, Fault> {
        let reply = self.optional("PWD").await?;
        Ok(reply
            .and_then(|reply| quoted(&reply))
            .filter(|path| path.starts_with('/')))
    }

    /// Something that makes no difference, so that nothing on the way
    /// takes the connection for a dead one.
    pub async fn stay(&mut self) -> Result<(), Fault> {
        self.optional("NOOP").await?;
        self.used = Instant::now();
        Ok(())
    }

    pub async fn quit(&mut self) {
        // The answer does not matter.
        let _ = self.stream.quit().await;
    }

    async fn enter(&mut self, folder: &str) -> Result<(), Fault> {
        let good = [Status::RequestedFileActionOk, Status::CommandOk];
        self.command(format!("CWD {folder}"), &good).await?;
        folder.clone_into(&mut self.folder);
        Ok(())
    }

    /// Leaves `path`: Windows does not remove a folder someone is in.
    async fn leave(&mut self, path: &str) -> Result<(), Fault> {
        let inside = self
            .folder
            .strip_prefix(path)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        if !inside {
            return Ok(());
        }
        let parent = split(path).map_or("/", |(folder, _)| folder).to_owned();
        match self.enter(&parent).await {
            Err(fault) if fault.lost.is_some() => Err(fault),
            _ => Ok(()),
        }
    }

    /// Runs a command that needs a connection for data. `EPSV` goes first,
    /// as it works with IPv6 and NAT; some servers or firewalls know only
    /// `PASV`.
    async fn open(&mut self, what: &Transfer<'_>, from: u64) -> Result<Data, Fault> {
        let mut waits = PORT_WAITS.into_iter();
        loop {
            self.used = Instant::now();
            self.dialed.store(false, Ordering::Relaxed);
            self.stream.set_mode(match self.passive {
                Passive::Old => Mode::Passive,
                _ => Mode::ExtendedPassive,
            });
            let from = usize::try_from(from)
                .map_err(|error| Fault::new(FileErrorKind::Unsupported, error))?;
            answer(ANSWER_LIMIT, self.stream.resume_transfer(from)).await?;
            let stream = &mut self.stream;
            let opened = match what {
                Transfer::Text(command) => {
                    let good = [Status::AboutToSend, Status::AlreadyOpen];
                    let opened = stream.custom_data_command(command, &good);
                    let opened = async { opened.await.map(|(_, data)| data) };
                    answer(ANSWER_LIMIT, opened).await
                }
                Transfer::Get(path) => answer(ANSWER_LIMIT, stream.retr_as_stream(path)).await,
                Transfer::Put(path) => answer(ANSWER_LIMIT, stream.put_with_stream(path)).await,
                Transfer::Append(path) => {
                    answer(ANSWER_LIMIT, stream.append_with_stream(path)).await
                }
            };
            match opened {
                Ok(data) => {
                    if self.passive == Passive::Untried {
                        self.passive = Passive::New;
                    }
                    return Ok(data);
                }
                Err(fault) if self.passive == Passive::Untried && fault.lost.is_none() => {
                    let refused = !self.dialed.load(Ordering::Relaxed);
                    if !refused && fault.error.kind != FileErrorKind::NoData {
                        // The way to the server is fine, just not the file.
                        self.passive = Passive::New;
                        return Err(fault);
                    }
                    self.passive = Passive::Old;
                }
                // Many small files use up the few ports some servers have.
                // It has not heard of the file yet, so asking again is safe.
                Err(fault) if fault.code == 425 && !self.dialed.load(Ordering::Relaxed) => {
                    let Some(wait) = waits.next() else {
                        return Err(fault);
                    };
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                }
                Err(fault) => return Err(fault),
            }
        }
    }

    /// The lines of a list, with their letters.
    async fn lines(&mut self, command: &str) -> Result<Vec<String>, Fault> {
        let mut data = match self.open(&Transfer::Text(command), 0).await {
            Ok(data) => data,
            Err(fault) if fault.error.detail.to_lowercase().contains("no files") => {
                // Some servers call an empty folder a failure.
                return Ok(Vec::new());
            }
            Err(fault) => return Err(fault),
        };
        let mut bytes = Vec::new();
        loop {
            match read(&mut data, &mut bytes, 64 * 1024).await? {
                0 => break,
                _ if bytes.len() > LONGEST_LIST => {
                    return Err(Fault::new(FileErrorKind::Other, "the list has no end"));
                }
                _ => {}
            }
        }
        answer(ANSWER_LIMIT, data.finish()).await?;
        let lines = bytes.split(|&byte| byte == b'\n');
        Ok(lines
            .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
            .filter(|line| !line.is_empty())
            .map(|line| self.letters.decode(line))
            .collect())
    }

    /// Lists the folder commands work in, `.` and `..` included.
    async fn read_list(&mut self) -> Result<Vec<Line>, Fault> {
        if self.features.mlsd {
            match self.lines("MLSD").await {
                Ok(lines) => {
                    let lines: Vec<Line> = lines.iter().filter_map(|line| machine(line)).collect();
                    self.tells_links |= lines.iter().any(|l| l.entry.meta.kind == Kind::Link);
                    return Ok(lines);
                }
                Err(fault) if fault.is_unknown_command() => self.features.mlsd = false,
                Err(fault) => return Err(fault),
            }
        }
        if self.hidden != Hidden::Not {
            match self.lines("LIST -a").await {
                Ok(lines) => {
                    let lines = parsed(&lines);
                    // One that takes `-a` for a name lists nothing.
                    let shown = lines
                        .as_ref()
                        .is_ok_and(|lines| lines.iter().any(|line| line.entry.name == "."));
                    if shown {
                        self.hidden = Hidden::Shown;
                    }
                    if self.hidden == Hidden::Shown {
                        return lines;
                    }
                }
                Err(fault) if fault.lost.is_some() => return Err(fault),
                Err(fault) if self.hidden == Hidden::Shown => return Err(fault),
                Err(_) => {}
            }
            self.hidden = Hidden::Not;
        }
        let lines = self.lines("LIST").await?;
        parsed(&lines)
    }

    /// Everything in a folder but `.` and `..`.
    async fn look(&mut self, folder: &str) -> Result<&[Line], Fault> {
        self.enter(folder).await?;
        let mut lines = self.read_list().await?;
        lines.retain(|line| {
            let name = &line.entry.name;
            if matches!(&**name, "." | "..") {
                return false;
            }
            if !is_plain(name) {
                // It would lead out of the folder.
                tracing::warn!("the server gave the name {name:?}, which is left out");
            }
            is_plain(name)
        });
        self.correct(folder, &mut lines).await?;
        let seen = self.seen.insert(Seen {
            folder: folder.to_owned(),
            at: Instant::now(),
            lines,
        });
        Ok(&seen.lines)
    }

    /// Turns the dates of a list into UTC. How far away they are is seen
    /// at a file, whose date the server also tells in UTC.
    async fn correct(&mut self, folder: &str, lines: &mut [Line]) -> Result<(), Fault> {
        const DAY: i64 = 86_400;
        // Midnight stands for an old file with no time at all.
        let has_time =
            |line: &Line| line.local && line.entry.meta.modified.is_some_and(|m| m % DAY != 0);
        if self.zone.is_none() {
            let sample = lines
                .iter()
                .find(|line| line.entry.meta.kind == Kind::File && has_time(line));
            if let Some((name, local)) =
                sample.and_then(|line| Some((&line.entry.name, line.entry.meta.modified?)))
            {
                let exact = self.date(&below(folder, name)).await?;
                let away = exact.map_or(0, |exact| exact - local);
                // Zones are quarters of an hour apart, and a list leaves
                // out the seconds. Anything else is a file that changed.
                let fits = away.abs() <= 15 * 3600 && away.rem_euclid(900) < 60;
                if fits || exact.is_none() {
                    self.zone = Some(away - away.rem_euclid(900));
                }
            }
        }
        let zone = self.zone.unwrap_or(0);
        for line in lines.iter_mut().filter(|line| has_time(line)) {
            line.entry.meta.modified = line.entry.meta.modified.map(|modified| modified + zone);
        }
        Ok(())
    }

    pub async fn list(&mut self, folder: &str) -> Result<Vec<Entry>, Fault> {
        match self.look(folder).await {
            Ok(lines) => Ok(lines.iter().map(|line| line.entry.clone()).collect()),
            Err(fault) if fault.lost.is_none() && fault.error.kind == FileErrorKind::Refused => {
                match self.size(folder).await? {
                    Some(_) => Err(Fault::new(FileErrorKind::NotAFolder, fault.error.detail)),
                    None => Err(fault),
                }
            }
            Err(fault) => Err(fault),
        }
    }

    /// The size of a file; `None` if it is no file, or the server does not
    /// tell.
    async fn size(&mut self, path: &str) -> Result<Option<u64>, Fault> {
        if !self.size {
            return Ok(None);
        }
        match self.command(format!("SIZE {path}"), &[Status::File]).await {
            Ok(reply) => Ok(reply.split_whitespace().last().and_then(|n| n.parse().ok())),
            Err(fault) if fault.lost.is_some() => Err(fault),
            Err(fault) if fault.error.kind == FileErrorKind::Name => Err(fault),
            Err(fault) => {
                self.size = !fault.is_unknown_command();
                Ok(None)
            }
        }
    }

    async fn date(&mut self, path: &str) -> Result<Option<i64>, Fault> {
        if !self.date {
            return Ok(None);
        }
        match self.command(format!("MDTM {path}"), &[Status::File]).await {
            Ok(reply) => Ok(reply.split_whitespace().last().and_then(stamp)),
            Err(fault) if fault.lost.is_some() => Err(fault),
            Err(fault) => {
                self.date = !fault.is_unknown_command();
                Ok(None)
            }
        }
    }

    /// The line about `path` in the list of its folder.
    async fn line(&mut self, path: &str) -> Result<Line, Fault> {
        let missing = || Fault::new(FileErrorKind::NotFound, path);
        let (folder, name) = split(path).ok_or_else(missing)?;
        let find = |lines: &[Line]| lines.iter().find(|line| line.entry.name == name).cloned();
        // Without `SIZE` only the list tells that a file is new.
        let good = |seen: &&Seen| seen.folder == folder && seen.at.elapsed() < LIST_LIFE;
        if let Some(seen) = self.seen.as_ref().filter(good).filter(|_| self.size) {
            return find(&seen.lines).ok_or_else(missing);
        }
        find(self.look(folder).await?).ok_or_else(missing)
    }

    /// About a file, if it is one.
    async fn file(&mut self, path: &str) -> Result<Option<Meta>, Fault> {
        let Some(size) = self.size(path).await? else {
            return Ok(None);
        };
        Ok(Some(Meta {
            kind: Kind::File,
            size: Some(size),
            modified: self.date(path).await?,
            mode: None,
        }))
    }

    /// About `path` itself. A link to a folder must not look like one, or
    /// deleting it would empty the folder; so only a list says what is
    /// a folder.
    pub async fn stat(&mut self, path: &str) -> Result<Meta, Fault> {
        if split(path).is_none() {
            return Ok(folder_meta());
        }
        match self.file(path).await? {
            Some(meta) => Ok(meta),
            None => Ok(self.line(path).await?.entry.meta),
        }
    }

    /// About what `path` leads to.
    pub async fn stat_target(&mut self, path: &str) -> Result<Meta, Fault> {
        if let Some(meta) = self.file(path).await? {
            return Ok(meta);
        }
        match self.enter(path).await {
            Ok(()) => return Ok(folder_meta()),
            Err(fault) if fault.lost.is_some() => return Err(fault),
            Err(_) => {}
        }
        let line = self.line(path).await?;
        match line.entry.meta.kind {
            // It leads nowhere.
            Kind::Link => Err(Fault::new(FileErrorKind::NotFound, path)),
            _ => Ok(line.entry.meta),
        }
    }

    pub async fn read_link(&mut self, path: &str) -> Result<String, Fault> {
        let line = self.line(path).await?;
        line.target
            .ok_or_else(|| Fault::new(FileErrorKind::Unsupported, path))
    }

    /// Fails if `folder` is a link, for servers whose lists call links to
    /// folders folders.
    pub async fn check_folder(&mut self, folder: &str) -> Result<(), Fault> {
        let Some((parent, name)) = split(folder) else {
            return Ok(());
        };
        if !self.features.mlsd || self.tells_links {
            return Ok(());
        }
        self.enter(parent).await?;
        let above = self.current().await?;
        self.enter(folder).await?;
        let inside = self.current().await?;
        let (Some(above), Some(inside)) = (above, inside) else {
            return Ok(());
        };
        // Some servers do not care for upper and lower case.
        if below(&above, name).to_lowercase() == inside.to_lowercase() {
            return Ok(());
        }
        Err(Fault::new(FileErrorKind::FolderLink, folder))
    }

    /// Its lists give exact dates.
    pub fn lists_exactly(&self) -> bool {
        self.features.mlsd
    }

    /// Changes the last list to what is there now, so that sending many
    /// files into a folder does not list it for each.
    fn changed(&mut self, path: &str, meta: Option<Meta>) {
        let Some((folder, name)) = split(path) else {
            return;
        };
        let Some(seen) = self.seen.as_mut().filter(|seen| seen.folder == folder) else {
            return;
        };
        seen.lines.retain(|line| line.entry.name != name);
        if let Some(meta) = meta {
            seen.lines.push(Line {
                entry: Entry::new(name.to_owned(), meta),
                target: None,
                local: false,
            });
        }
    }

    pub async fn create_folder(&mut self, path: &str) -> Result<(), Fault> {
        // ProFTPD says that it made a folder that was there, even if it
        // is a link to somewhere else.
        match self.line(path).await {
            Ok(_) => return Err(Fault::new(FileErrorKind::Exists, path)),
            Err(fault) if fault.lost.is_some() => return Err(fault),
            Err(_) => {}
        }
        let good = [
            Status::PathCreated,
            Status::RequestedFileActionOk,
            Status::CommandOk,
        ];
        match self.command(format!("MKD {path}"), &good).await {
            Ok(_) => {
                self.changed(path, Some(folder_meta()));
                Ok(())
            }
            Err(fault) if fault.lost.is_none() && fault.error.kind == FileErrorKind::Refused => {
                // The list that said it is free may be old.
                self.seen = None;
                match self.enter(path).await {
                    Ok(()) => Err(Fault::new(FileErrorKind::Exists, fault.error.detail)),
                    Err(lost) if lost.lost.is_some() => Err(lost),
                    Err(_) => Err(fault),
                }
            }
            Err(fault) => {
                self.seen = None;
                Err(fault)
            }
        }
    }

    pub async fn remove_file(&mut self, path: &str) -> Result<(), Fault> {
        let good = [Status::RequestedFileActionOk, Status::CommandOk];
        self.command(format!("DELE {path}"), &good).await?;
        self.changed(path, None);
        Ok(())
    }

    pub async fn remove_folder(&mut self, path: &str) -> Result<(), Fault> {
        self.leave(path).await?;
        let good = [Status::RequestedFileActionOk, Status::CommandOk];
        match self.command(format!("RMD {path}"), &good).await {
            Ok(_) => {
                self.changed(path, None);
                Ok(())
            }
            Err(fault) if fault.lost.is_none() && fault.error.kind == FileErrorKind::Refused => {
                match self.look(path).await {
                    Ok(left) if !left.is_empty() => {
                        Err(Fault::new(FileErrorKind::NotEmpty, fault.error.detail))
                    }
                    Err(lost) if lost.lost.is_some() => Err(lost),
                    _ => Err(fault),
                }
            }
            Err(fault) => Err(fault),
        }
    }

    pub async fn rename(&mut self, from: &str, to: &str) -> Result<(), Fault> {
        self.leave(from).await?;
        self.seen = None;
        self.command(format!("RNFR {from}"), &[Status::RequestFilePending])
            .await?;
        let good = [Status::RequestedFileActionOk, Status::CommandOk];
        self.command(format!("RNTO {to}"), &good).await?;
        Ok(())
    }

    pub async fn set_mode(&mut self, path: &str, mode: u32) -> Result<(), Fault> {
        let good = [Status::CommandOk, Status::RequestedFileActionOk];
        let command = format!("SITE CHMOD {:03o} {path}", mode & 0o7777);
        self.command(command, &good).await?;
        self.seen = None;
        Ok(())
    }

    pub async fn start_read(&mut self, path: &str, from: u64) -> Result<Data, Fault> {
        let opened = self.open(&Transfer::Get(path), from).await;
        match from {
            0 => opened,
            _ => opened.map_err(Fault::of_resuming),
        }
    }

    pub async fn start_write(&mut self, path: &str, start: Start) -> Result<Data, Fault> {
        match start {
            Start::New => {
                // The protocol has no way to say that nothing may be lost.
                let there = match self.size(path).await? {
                    Some(_) => true,
                    None if self.size => false,
                    None => match self.line(path).await {
                        Ok(_) => true,
                        Err(fault) if fault.error.kind == FileErrorKind::NotFound => false,
                        Err(fault) => return Err(fault),
                    },
                };
                if there {
                    return Err(Fault::new(FileErrorKind::Exists, path));
                }
                self.open(&Transfer::Put(path), 0).await
            }
            Start::Over | Start::At(0) => self.open(&Transfer::Put(path), 0).await,
            Start::At(from) => {
                let opened = match self.size(path).await? {
                    // More servers allow this than the other.
                    Some(size) if size == from => self.open(&Transfer::Append(path), 0).await,
                    Some(size) if size < from => {
                        // There would be a hole in it.
                        return Err(Fault::new(FileErrorKind::NotTheSame, path));
                    }
                    _ => self.open(&Transfer::Put(path), from).await,
                };
                opened.map_err(Fault::of_resuming)
            }
        }
    }

    /// The end of an upload: what the server has of it now.
    pub async fn written(&mut self, path: &str, modified: Option<i64>) -> Result<Meta, Fault> {
        if self.features.mfmt {
            if let Some(stamp) = modified.and_then(to_stamp) {
                let set = self.command(format!("MFMT {stamp} {path}"), &[Status::File]);
                match set.await {
                    Err(fault) if fault.lost.is_some() => return Err(fault),
                    Err(fault) => {
                        tracing::debug!("the date stays: {}", fault.error.detail);
                    }
                    Ok(_) => {}
                }
            }
        }
        // The list is older than the file.
        if !self.size {
            self.seen = None;
        }
        let meta = self.stat(path).await?;
        self.changed(path, Some(meta));
        Ok(meta)
    }

    /// Why the server stopped taking an upload. It says so in the answer
    /// that would come at the end. The connection is of no use after that.
    pub async fn why(&mut self) -> Option<FileError> {
        let good = [Status::ClosingDataConnection];
        let reply = self.stream.read_response_in(&good);
        match answer(Duration::from_secs(5), reply).await {
            Err(fault) if fault.lost.is_none() => Some(fault.error),
            _ => None,
        }
    }
}

/// What a connection for data is for.
enum Transfer<'a> {
    Text(&'a str),
    Get(&'a str),
    Put(&'a str),
    Append(&'a str),
}

/// The files in the lines of `LIST`.
fn parsed(lines: &[String]) -> Result<Vec<Line>, Fault> {
    let now = now();
    let found: Vec<Line> = lines.iter().filter_map(|line| human(line, now)).collect();
    let strange = lines
        .iter()
        .find(|line| !line.to_lowercase().starts_with("total"));
    match strange {
        // An empty folder would be a lie.
        Some(line) if found.is_empty() => Err(Fault::new(
            FileErrorKind::Unsupported,
            format!("the list cannot be read: {line}"),
        )),
        _ => Ok(found),
    }
}

/// Reads some more to the end of `bytes`, up to `most`. 0 is the end.
pub(crate) async fn read(
    data: &mut Data,
    bytes: &mut Vec<u8>,
    most: usize,
) -> Result<usize, Fault> {
    bytes.reserve(most);
    let mut space = data.take(most as u64);
    let got = match tokio::time::timeout(ANSWER_LIMIT, space.read_buf(bytes)).await {
        Ok(got) => got,
        Err(_) => return Err(Fault::silent()),
    };
    match got {
        Ok(got) => Ok(got),
        // Many servers just close an encrypted connection. Whether that
        // was the end is in their answer, and in the size of the file.
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(0),
        Err(error) => Err(Fault::lost(sondalink_core::reach::io_error(&error))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_are_read() {
        assert_eq!(quoted("257 \"/a\" is the folder").as_deref(), Some("/a"));
        assert_eq!(quoted("257 \"/a \"\"b\"\"\"").as_deref(), Some("/a \"b\""));
        assert_eq!(quoted("257 /a"), None);
        let read = features("211-Features:\r\n MLST type*;size*;\r\n UTF8\r\n211 End");
        let expected = Features {
            mlsd: true,
            mfmt: false,
            utf8: true,
        };
        assert_eq!(read, expected);
        assert_eq!(features("211 no features"), Features::default());
    }

    #[test]
    fn paths_are_split() {
        assert_eq!(split("/a/b c"), Some(("/a", "b c")));
        assert_eq!(split("/a"), Some(("/", "a")));
        assert_eq!(split("/"), None);
        assert_eq!(below("/", "a"), "/a");
        assert_eq!(below("/a", "b"), "/a/b");
    }

    #[test]
    fn a_strange_list_is_no_empty_folder() {
        let lines = |text: &[&str]| parsed(&text.iter().map(|&l| l.into()).collect::<Vec<_>>());
        assert!(lines(&[]).unwrap().is_empty());
        assert!(lines(&["total 0"]).unwrap().is_empty());
        assert!(lines(&["+i8388621.29609,m824255902,/,\tdev"]).is_err());
    }
}
