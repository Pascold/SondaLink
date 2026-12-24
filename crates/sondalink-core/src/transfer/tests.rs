//! Transfers between two folders of this computer, one of which plays the
//! server.

use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64};
use std::sync::mpsc;

use async_trait::async_trait;

use super::*;
use crate::connect::{Answer, Connector, Context, Login, Question, ServerInfo};
use crate::files::{Capabilities, Entry, FileReader, FileWriter, Start};
use crate::known_hosts::HostKey;
use crate::secrets::MemoryStore;
use crate::terminal::{Link, Shell, Size};
use crate::worker::Worker;

const SOON: Duration = Duration::from_secs(20);

/// What the server does wrong.
#[derive(Default)]
struct Faults {
    /// Bytes until the connection breaks, once. 0 for never.
    cut_after: AtomicU64,
    /// Connections it takes.
    most: AtomicU32,
    logins: AtomicU32,
    open: AtomicU32,
    /// Every piece takes this many milliseconds.
    slow: AtomicU64,
}

impl Faults {
    async fn piece(&self, bytes: usize) -> Result<(), FileError> {
        tokio::time::sleep(Duration::from_millis(self.slow.load(Ordering::SeqCst))).await;
        let left = self.cut_after.load(Ordering::SeqCst);
        if left == 0 {
            return Ok(());
        }
        let left = left.saturating_sub(bytes as u64);
        self.cut_after.store(left, Ordering::SeqCst);
        match left {
            0 => Err(FileError::closed()),
            _ => Ok(()),
        }
    }
}

struct FakeServer(Arc<Faults>);

struct Counted<T>(T, Arc<Faults>);

#[async_trait]
impl FileReader for Counted<Box<dyn FileReader>> {
    async fn read(&mut self) -> Result<Option<Vec<u8>>, FileError> {
        let piece = self.0.read().await?;
        self.1.piece(piece.as_ref().map_or(0, Vec::len)).await?;
        Ok(piece)
    }

    async fn meta(&mut self) -> Result<Meta, FileError> {
        self.0.meta().await
    }
}

#[async_trait]
impl FileWriter for Counted<Box<dyn FileWriter>> {
    fn piece(&self) -> usize {
        self.0.piece()
    }

    async fn write(&mut self, piece: Vec<u8>) -> Result<(), FileError> {
        self.1.piece(piece.len()).await?;
        self.0.write(piece).await
    }

    fn confirmed(&self) -> u64 {
        self.0.confirmed()
    }

    async fn finish(&mut self, modified: Option<i64>) -> Result<Meta, FileError> {
        self.0.finish(modified).await
    }
}

#[async_trait]
impl RemoteFs for FakeServer {
    fn capabilities(&self) -> Capabilities {
        LocalFs.capabilities()
    }
    fn is_shared(&self) -> bool {
        true
    }
    fn join(&self, folder: &str, name: &str) -> Result<String, FileError> {
        LocalFs.join(folder, name)
    }
    async fn read(
        &self,
        path: &str,
        from: u64,
        size: Option<u64>,
    ) -> Result<Box<dyn FileReader>, FileError> {
        let reader = LocalFs.read(path, from, size).await?;
        Ok(Box::new(Counted(reader, self.0.clone())))
    }
    async fn write(&self, path: &str, start: Start) -> Result<Box<dyn FileWriter>, FileError> {
        let writer = LocalFs.write(path, start).await?;
        Ok(Box::new(Counted(writer, self.0.clone())))
    }
    async fn home(&self) -> Result<String, FileError> {
        LocalFs.home().await
    }
    async fn list(&self, folder: &str) -> Result<Vec<Entry>, FileError> {
        LocalFs.list(folder).await
    }
    async fn stat(&self, path: &str) -> Result<Meta, FileError> {
        LocalFs.stat(path).await
    }
    async fn stat_target(&self, path: &str) -> Result<Meta, FileError> {
        LocalFs.stat_target(path).await
    }
    async fn read_link(&self, path: &str) -> Result<String, FileError> {
        LocalFs.read_link(path).await
    }
    async fn create_folder(&self, path: &str) -> Result<(), FileError> {
        LocalFs.create_folder(path).await
    }
    async fn create_file(&self, path: &str) -> Result<(), FileError> {
        LocalFs.create_file(path).await
    }
    async fn create_link(&self, path: &str, target: &str) -> Result<(), FileError> {
        LocalFs.create_link(path, target).await
    }
    async fn rename(&self, from: &str, to: &str) -> Result<(), FileError> {
        LocalFs.rename(from, to).await
    }
    async fn remove_file(&self, path: &str) -> Result<(), FileError> {
        LocalFs.remove_file(path).await
    }
    async fn remove_folder(&self, path: &str) -> Result<(), FileError> {
        LocalFs.remove_folder(path).await
    }
    async fn set_mode(&self, path: &str, mode: u32) -> Result<(), FileError> {
        LocalFs.set_mode(path, mode).await
    }
    async fn closed(&self) -> ConnectError {
        std::future::pending().await
    }
}

struct FakeLink(ServerInfo, Arc<Faults>);

#[async_trait]
impl Link for FakeLink {
    fn server(&self) -> &ServerInfo {
        &self.0
    }
    async fn shell(&self, _size: Size) -> Result<Shell, ConnectError> {
        Err(ConnectError::cancelled())
    }
    async fn files(&self) -> Result<Arc<dyn RemoteFs>, ConnectError> {
        Ok(Arc::new(FakeServer(self.1.clone())))
    }
    async fn close(&self) {
        self.1.open.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Wants the password `pw`.
struct FakeProtocol(Arc<Faults>);

#[async_trait]
impl Connector for FakeProtocol {
    async fn login(&self, context: &Context) -> Result<Login, ConnectError> {
        assert!(context.bulk);
        let password = match context.first_secret().await? {
            Some(password) => password,
            None => {
                let question = Question::Password {
                    user: String::new(),
                    host: String::new(),
                    again: false,
                    can_remember: false,
                    remember: false,
                };
                let answer = context.ask(question).await?;
                answer.values.first().cloned().unwrap_or_default()
            }
        };
        assert_eq!(password.expose(), "pw");
        if self.0.open.load(Ordering::SeqCst) >= self.0.most.load(Ordering::SeqCst) {
            return Err(ConnectError::new(ErrorKind::Closed, "too many"));
        }
        self.0.open.fetch_add(1, Ordering::SeqCst);
        self.0.logins.fetch_add(1, Ordering::SeqCst);
        let server = ServerInfo {
            software: "fake".into(),
            host_key: HostKey {
                algorithm: "a".into(),
                fingerprint: "b".into(),
            },
        };
        Ok(Login {
            link: Box::new(FakeLink(server, self.0.clone())),
            remembered: false,
        })
    }
}

struct Desk {
    dir: tempfile::TempDir,
    faults: Arc<Faults>,
    events: mpsc::Receiver<Event>,
    transfers: Transfers,
    worker: Worker,
}

fn session() -> Session {
    Session {
        host: "server".into(),
        user: "me".into(),
        ..Session::default()
    }
}

fn text(path: &Path) -> String {
    crate::files::name::from_os(std::path::absolute(path).unwrap().as_os_str())
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for side in ["here", "there"] {
            std::fs::create_dir(dir.path().join(side)).unwrap();
        }
        let faults = Arc::new(Faults::default());
        faults.most.store(100, Ordering::SeqCst);
        let (sender, events) = mpsc::channel();
        let listener = move |event| {
            let _ = sender.send(event);
        };
        let protocol = Arc::new(FakeProtocol(faults.clone()));
        let store = Arc::new(MemoryStore::default());
        let worker = Worker::start(protocol, store, None, listener).unwrap();
        let file = dir.path().join("queue.json");
        let transfers = worker
            .transfers(Some(file), TransferConfig::default())
            .unwrap();
        Self {
            dir,
            faults,
            events,
            transfers,
            worker,
        }
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(name)
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn read(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.path(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let entries = std::fs::read_dir(self.path(folder)).unwrap();
        let mut names: Vec<_> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn add(&self, direction: Direction, names: &[&str]) {
        let (here, there) = (text(&self.path("here")), text(&self.path("there")));
        let (from, to) = match direction {
            Direction::Upload => (here, there),
            Direction::Download => (there, here),
        };
        let wanted = names.iter().map(|name| Wanted {
            direction,
            from: from.clone(),
            name: (*name).into(),
            to: to.clone(),
            size: None,
        });
        let typed = Some("pw".into());
        self.transfers.add(&session(), typed, wanted.collect());
    }

    /// Waits until the queue looks as it should.
    fn until(&self, what: impl Fn(&Summary) -> bool) -> Summary {
        let end = std::time::Instant::now() + SOON;
        loop {
            let left = end.saturating_duration_since(std::time::Instant::now());
            match self.events.recv_timeout(left) {
                Ok(Event::Transfers(summary)) if what(&summary) => return *summary,
                Ok(_) => {}
                Err(_) => panic!("never happened: {:?}", self.transfers.summary()),
            }
        }
    }

    fn until_idle(&self) -> Summary {
        // An event may be older than what was added last.
        self.until(|summary| summary.queued == 0 && self.transfers.summary().queued == 0)
    }

    fn errors(&self) -> Vec<FileErrorKind> {
        let rows = self.transfers.rows(Tab::Failed, 0, 100);
        rows.into_iter().map(|r| r.error.unwrap().kind).collect()
    }

    fn ids(&self, tab: Tab) -> HashSet<ItemId> {
        self.transfers.all(tab).into_iter().collect()
    }
}

fn bytes(size: usize, seed: u8) -> Vec<u8> {
    let mut state = u32::from(seed) + 1;
    let next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    };
    std::iter::repeat_with(next).take(size).collect()
}

#[test]
fn folders_go_both_ways() {
    let desk = Desk::new();
    for number in 0..300 {
        let name = format!("here/tree/{}/{number}.txt", number % 7);
        desk.write(&name, format!("file {number}").as_bytes());
    }
    let large = bytes(3_000_000, 1);
    desk.write("here/tree/large", &large);
    desk.write("here/tree/empty", b"");
    std::fs::create_dir(desk.path("here/tree/hollow")).unwrap();
    desk.add(Direction::Upload, &["tree"]);
    let summary = desk.until_idle();
    assert_eq!((summary.failed, summary.done), (0, 302));
    let totals = summary.totals;
    assert_eq!((totals.files, totals.files_done), (302, 302));
    assert_eq!(summary.totals.bytes_done, summary.totals.bytes);
    assert_eq!(desk.read("there/tree/large"), large);
    assert_eq!(desk.read("there/tree/3/66.txt"), b"file 66");
    assert_eq!(desk.names("there/tree").len(), 10);
    // More connections than allowed were never open.
    assert!(desk.faults.logins.load(Ordering::SeqCst) <= 2);

    std::fs::remove_dir_all(desk.path("here/tree")).unwrap();
    desk.add(Direction::Download, &["tree"]);
    let summary = desk.until(|s| s.queued == 0 && s.done == 604);
    assert_eq!(summary.failed, 0);
    assert_eq!(desk.read("here/tree/large"), large);
    assert_eq!(desk.read("here/tree/empty"), b"");
    // Nothing is left beside the files.
    assert_eq!(desk.names("here/tree/3"), desk.names("there/tree/3"));
    let date = |name| {
        std::fs::metadata(desk.path(name))
            .unwrap()
            .modified()
            .unwrap()
    };
    let seconds = |name| {
        date(name)
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    };
    assert_eq!(seconds("here/tree/large"), seconds("there/tree/large"));
}

#[test]
fn a_cut_connection_goes_on_where_it_was() {
    for direction in [Direction::Upload, Direction::Download] {
        let desk = Desk::new();
        let large = bytes(6_000_000, 2);
        let (source, target) = match direction {
            Direction::Upload => ("here/large", "there/large"),
            Direction::Download => ("there/large", "here/large"),
        };
        desk.write(source, &large);
        desk.faults.cut_after.store(4_000_000, Ordering::SeqCst);
        desk.add(direction, &["large"]);
        let waits = desk.until(|s| !s.problems.is_empty());
        assert!(waits.problems[0].again_in.is_some());
        let row = &desk.transfers.rows(Tab::Queued, 0, 1)[0];
        assert!(row.done > 1_000_000, "{row:?}");
        let summary = desk.until_idle();
        assert_eq!((summary.failed, summary.done), (0, 1));
        assert!(desk.read(target) == large);
        assert_eq!(desk.faults.logins.load(Ordering::SeqCst), 2);
        // Only the rest was sent again.
        assert!(desk.transfers.hub.engine().moved < 7_000_000);
        assert_eq!(desk.names("here").len(), 1);
    }
}

#[test]
fn a_file_that_changed_starts_over() {
    let desk = Desk::new();
    desk.write("there/f", &bytes(6_000_000, 3));
    desk.faults.cut_after.store(4_000_000, Ordering::SeqCst);
    desk.add(Direction::Download, &["f"]);
    desk.until(|s| !s.problems.is_empty());
    let other = bytes(5_000_000, 4);
    desk.write("there/f", &other);
    desk.until_idle();
    assert!(desk.read("here/f") == other);
    assert_eq!(desk.names("here"), ["f"]);
}

#[test]
fn a_taken_name_is_asked_about_and_blocks_nobody() {
    let desk = Desk::new();
    for (name, there, here) in [("a", "new a", "old"), ("b", "new b", "old")] {
        desk.write(&format!("there/d/{name}"), there.as_bytes());
        desk.write(&format!("here/d/{name}"), here.as_bytes());
    }
    desk.write("there/d/free", b"free");
    desk.add(Direction::Download, &["d"]);
    let summary = desk.until(|s| s.asking == 2 && s.done == 1);
    assert_eq!(desk.read("here/d/free"), b"free");
    let question = summary.question.unwrap();
    // Both are looked at at once, so either may be asked about first.
    let (one, other) = match question.name.as_str() {
        "a" => ("a", "b"),
        _ => ("b", "a"),
    };
    assert_eq!((question.name.as_str(), question.more), (one, 1));
    assert_eq!(
        (question.source.size, question.target.size),
        (Some(5), Some(3))
    );
    let path = |name: &str| format!("here/d/{name}");
    assert_eq!(desk.read(&path(one)), b"old");
    desk.transfers
        .answer(question.id, Decision::KeepBoth, false);
    let question = desk
        .until(|s| s.asking == 1 && s.done == 2)
        .question
        .unwrap();
    let second = format!("{one} (2)");
    assert!(desk.names("here/d").contains(&second));
    desk.transfers
        .answer(question.id, Decision::Overwrite, true);
    desk.until_idle();
    let new = |name| format!("new {name}").into_bytes();
    assert_eq!(desk.read(&path(other)), new(other));
    assert_eq!(desk.read(&path(one)), b"old");
    assert_eq!(desk.read(&path(&second)), new(one));
}

#[test]
fn decisions_do_what_they_say() {
    let whole = bytes(200_000, 5);
    let beginning = whole[..150_000].to_vec();
    let other = bytes(150_000, 6);
    for direction in [Direction::Upload, Direction::Download] {
        for (decision, target, becomes) in [
            (Decision::Skip, &other, &other),
            (Decision::Overwrite, &other, &whole),
            (Decision::IfSizeDiffers, &other, &whole),
            // The target is newer than the source.
            (Decision::IfNewer, &other, &other),
            (Decision::Resume, &beginning, &whole),
            (Decision::Resume, &other, &other),
        ] {
            let desk = Desk::new();
            let (from, to) = match direction {
                Direction::Upload => ("here/f", "there/f"),
                Direction::Download => ("there/f", "here/f"),
            };
            desk.write(from, &whole);
            desk.write(to, target);
            let written = std::fs::File::options().write(true).open(desk.path(to));
            let later = std::time::SystemTime::now() + Duration::from_secs(60);
            written.unwrap().set_modified(later).unwrap();
            desk.add(direction, &["f"]);
            let id = desk.until(|s| s.asking == 1).question.unwrap().id;
            desk.transfers.answer(id, decision, false);
            desk.until_idle();
            assert!(desk.read(to) == *becomes, "{direction:?} {decision:?}");
            let not_the_same = decision == Decision::Resume && becomes == target;
            let expected = [FileErrorKind::NotTheSame];
            assert_eq!(desk.errors(), expected[..usize::from(not_the_same)]);
        }
    }
}

#[test]
fn pausing_keeps_the_part_and_cancelling_removes_it() {
    let desk = Desk::new();
    let large = bytes(8_000_000, 7);
    desk.write("there/f", &large);
    desk.write("here/f", b"old");
    desk.faults.slow.store(40, Ordering::SeqCst);
    desk.add(Direction::Download, &["f"]);
    let id = desk.until(|s| s.asking == 1).question.unwrap().id;
    desk.transfers.answer(id, Decision::Overwrite, false);
    desk.until(|s| s.moving.first().is_some_and(|m| m.done > 1_000_000));
    desk.transfers.pause(true);
    let paused = desk.until(|s| s.paused && s.moving.is_empty());
    assert!(paused.totals.bytes_done > 1_000_000, "it still counts");
    assert_eq!(desk.names("here"), ["f", "f.part"]);
    assert_eq!(desk.read("here/f"), b"old");
    desk.transfers.pause(false);
    desk.until(|s| s.moving.first().is_some_and(|m| m.done > 2_000_000));
    desk.transfers.remove(&desk.ids(Tab::Queued));
    desk.until_idle();
    assert_eq!(desk.names("here"), ["f"]);
    assert_eq!(desk.read("here/f"), b"old");

    // An upload that is cancelled leaves nothing half done either.
    desk.write("here/up", &large);
    desk.add(Direction::Upload, &["up"]);
    desk.until(|s| s.moving.first().is_some_and(|m| m.done > 1_000_000));
    desk.transfers.remove(&desk.ids(Tab::Queued));
    desk.until_idle();
    assert_eq!(desk.names("there"), ["f"]);
}

#[test]
fn the_queue_survives_and_waits() {
    let mut desk = Desk::new();
    let large = bytes(8_000_000, 8);
    desk.write("there/f", &large);
    desk.write("there/g", b"g");
    desk.faults.slow.store(40, Ordering::SeqCst);
    let settings = TransferConfig {
        connections: 1,
        ..TransferConfig::default()
    };
    desk.transfers.set(settings);
    desk.add(Direction::Download, &["f", "g", "gone"]);
    desk.until(|s| s.moving.iter().any(|m| m.done > 1_000_000));
    // A second one with the same file must not touch it.
    let file = desk.path("queue.json");
    let second = desk.worker.transfers(Some(file.clone()), settings).unwrap();
    assert!(second.summary().unsaved);
    drop(second);
    desk.transfers.finish();
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(!saved.contains("pw"), "{saved}");
    // Its lock goes with it.
    desk.transfers = desk.worker.transfers(None, settings).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    desk.transfers = desk.worker.transfers(Some(file), settings).unwrap();
    let summary = desk.transfers.summary();
    assert!(summary.paused && !summary.unsaved, "{summary:?}");
    assert!(summary.queued > 0 && summary.moving.is_empty());
    assert!(summary.totals.bytes_done > 1_000_000);
    let first = &desk.transfers.rows(Tab::Queued, 0, 1)[0];
    assert!(first.done > 1_000_000);

    // The password was not saved, so it is asked for.
    desk.transfers.pause(false);
    let id = loop {
        if let Event::Asked { id, request, .. } = desk.events.recv_timeout(SOON).unwrap() {
            assert!(request >= FIRST_REQUEST);
            break id;
        }
    };
    let answer = Answer {
        values: vec!["pw".into()],
        remember: false,
    };
    desk.worker.answer(id, Some(answer));
    desk.until(|s| s.queued == 0 && !s.paused);
    assert!(desk.read("here/f") == large);
    assert_eq!(desk.names("here"), ["f", "g"]);
    assert_eq!(desk.errors(), [FileErrorKind::NotFound]);
}

#[test]
fn a_server_that_takes_one_connection_gets_one() {
    let desk = Desk::new();
    desk.faults.most.store(1, Ordering::SeqCst);
    desk.faults.slow.store(5, Ordering::SeqCst);
    for number in 0..5 {
        desk.write(&format!("here/{number}"), &bytes(900_000, number));
    }
    desk.add(Direction::Upload, &["0", "1", "2", "3", "4"]);
    let summary = desk.until_idle();
    assert_eq!((summary.done, summary.failed), (5, 0));
    assert_eq!(desk.faults.logins.load(Ordering::SeqCst), 1);
}

#[test]
fn giving_up_the_password_stops_the_server_and_not_the_queue() {
    let desk = Desk::new();
    desk.write("here/f", b"f");
    let wanted = Wanted {
        direction: Direction::Upload,
        from: text(&desk.path("here")),
        name: "f".into(),
        to: text(&desk.path("there")),
        size: None,
    };
    desk.transfers.add(&session(), None, vec![wanted]);
    loop {
        if let Event::Asked { id, .. } = desk.events.recv_timeout(SOON).unwrap() {
            desk.worker.answer(id, None);
            break;
        }
    }
    let summary = desk.until(|s| !s.problems.is_empty());
    assert_eq!(summary.queued, 1);
    assert_eq!(summary.problems[0].again_in, None);
    assert_eq!(summary.problems[0].error.kind, ErrorKind::Cancelled);
}

/// A folder that only gives names, some of them bad.
struct Names(Vec<&'static str>);

#[async_trait]
impl RemoteFs for Names {
    fn capabilities(&self) -> Capabilities {
        LocalFs.capabilities()
    }
    async fn home(&self) -> Result<String, FileError> {
        Ok("/".into())
    }
    async fn list(&self, _folder: &str) -> Result<Vec<Entry>, FileError> {
        let meta = Meta {
            kind: Kind::File,
            size: Some(1),
            modified: None,
            mode: None,
        };
        Ok(self
            .0
            .iter()
            .map(|n| Entry::new((*n).into(), meta))
            .collect())
    }
    async fn stat(&self, path: &str) -> Result<Meta, FileError> {
        Err(FileError::new(FileErrorKind::NotFound, path))
    }
    async fn stat_target(&self, path: &str) -> Result<Meta, FileError> {
        self.stat(path).await
    }
    async fn read_link(&self, path: &str) -> Result<String, FileError> {
        Ok(path.into())
    }
    async fn create_folder(&self, _: &str) -> Result<(), FileError> {
        Ok(())
    }
    async fn create_file(&self, _: &str) -> Result<(), FileError> {
        Ok(())
    }
    async fn create_link(&self, _: &str, _: &str) -> Result<(), FileError> {
        Ok(())
    }
    async fn rename(&self, _: &str, _: &str) -> Result<(), FileError> {
        Ok(())
    }
    async fn remove_file(&self, _: &str) -> Result<(), FileError> {
        Ok(())
    }
    async fn remove_folder(&self, _: &str) -> Result<(), FileError> {
        Ok(())
    }
    async fn set_mode(&self, _: &str, _: u32) -> Result<(), FileError> {
        Ok(())
    }
    async fn closed(&self) -> ConnectError {
        std::future::pending().await
    }
}

#[tokio::test]
async fn names_of_a_server_stay_in_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let here = text(dir.path());
    let server = Names(vec!["ok", "..", "../../evil", "/etc/passwd", "a/b", ""]);
    let (target, found) = copy::look_into(&server, &LocalFs, "/", &here, "d", true)
        .await
        .unwrap();
    assert_eq!(target, LocalFs.join(&here, "d").unwrap());
    let good: Vec<_> = found.iter().filter(|f| f.problem.is_none()).collect();
    assert_eq!(good.len(), 1);
    assert_eq!(good[0].name, "ok");
    for name in ["..", "../x", "a/b", "", "/x"] {
        assert!(copy::target_name(&LocalFs, name).is_err(), "{name:?}");
    }
    #[cfg(windows)]
    for (name, becomes) in [
        ("..\\..\\evil", ".._.._evil"),
        ("C:\\evil", "C__evil"),
        ("CON", "CON_"),
        ("nul.txt", "nul_.txt"),
        ("stream:x", "stream_x"),
        ("dot.", "dot_"),
        ("space ", "space_"),
        ("...", ".._"),
        ("what?", "what_"),
    ] {
        assert_eq!(copy::target_name(&LocalFs, name).unwrap(), becomes);
    }
}

#[test]
fn links_lead_nowhere() {
    let desk = Desk::new();
    desk.write("outside/keep", b"keep");
    desk.write("there/d/sub/keep", b"evil");
    desk.write("there/d/file", b"file");
    std::fs::create_dir_all(desk.path("here/d")).unwrap();
    // The folder of that name leads out of the chosen one.
    crate::files::local::link_folder(&desk.path("here/d/sub"), &desk.path("outside"));
    // And the server has a folder that leads in circles.
    crate::files::local::link_folder(&desk.path("there/d/up"), &desk.path("there/d"));
    desk.add(Direction::Download, &["d"]);
    let summary = desk.until_idle();
    assert_eq!((summary.done, summary.failed), (1, 2));
    assert_eq!(desk.read("outside/keep"), b"keep");
    assert_eq!(desk.errors(), [FileErrorKind::FolderLink; 2]);
}

#[test]
fn a_file_that_is_there_already_is_not_copied_again() {
    let desk = Desk::new();
    desk.write("there/f", b"f");
    desk.add(Direction::Download, &["f"]);
    desk.until_idle();
    // As after a crash that lost the end of the file.
    let mut engine = desk.transfers.hub.engine();
    let mut item = engine
        .queue
        .item(engine.queue.all(Tab::Done)[0])
        .unwrap()
        .clone();
    item.again = true;
    engine.queue.add(item);
    desk.transfers.hub.schedule(&mut engine);
    drop(engine);
    let summary = desk.until(|s| s.queued == 0 && s.done == 2);
    assert_eq!((summary.asking, summary.failed), (0, 0));
}

#[cfg(windows)]
#[test]
fn names_that_only_differ_in_case_do_not_replace_each_other() {
    let desk = Desk::new();
    let mut engine = desk.transfers.hub.engine();
    let target = same_target(Direction::Download, "C:\\x\\A.txt".into());
    assert!(engine.queue.claim(&target, "/A.txt"));
    assert!(engine.queue.claim(&target, "/A.txt"));
    let target = same_target(Direction::Download, "C:\\x\\a.txt".into());
    assert!(!engine.queue.claim(&target, "/a.txt"));
}

#[test]
fn the_speed_is_limited() {
    let desk = Desk::new();
    desk.write("here/f", &bytes(3 * 1024 * 1024, 9));
    desk.transfers.set(TransferConfig {
        upload_limit: 2048,
        ..TransferConfig::default()
    });
    let start = std::time::Instant::now();
    desk.add(Direction::Upload, &["f"]);
    desk.until_idle();
    let took = start.elapsed();
    assert!(took > Duration::from_millis(1100), "{took:?}");
    assert!(took < Duration::from_secs(6), "{took:?}");
}

#[test]
fn overwriting_copies_a_file_that_looks_the_same() {
    let desk = Desk::new();
    desk.write("here/f", b"new");
    desk.write("there/f", b"old");
    let date = std::time::SystemTime::now() - Duration::from_secs(60);
    for name in ["here/f", "there/f"] {
        let file = std::fs::File::options().write(true).open(desk.path(name));
        file.unwrap().set_modified(date).unwrap();
    }
    desk.add(Direction::Upload, &["f"]);
    let id = desk.until(|s| s.asking == 1).question.unwrap().id;
    desk.transfers.answer(id, Decision::Overwrite, false);
    desk.until_idle();
    assert_eq!(desk.read("there/f"), b"new");
}

#[test]
fn items_change_places() {
    let desk = Desk::new();
    desk.transfers.pause(true);
    let mut engine = desk.transfers.hub.engine();
    let session = session();
    let queue = &mut engine.queue;
    let server = queue.server(&session);
    let template = Item {
        id: 0,
        server,
        batch: 1,
        direction: Direction::Upload,
        from: "/".into(),
        to: "/".into(),
        name: String::new(),
        folder: false,
        size: Some(10),
        modified: None,
        top: false,
        decision: None,
        started: None,
        again: false,
        held: false,
        failure: None,
        conflict: None,
        skipped: false,
    };
    let ids: Vec<_> = (0..5).map(|_| queue.add(template.clone())).collect();
    let set = |numbers: &[usize]| numbers.iter().map(|n| ids[*n]).collect::<HashSet<_>>();
    let order = |queue: &Queue| -> Vec<usize> {
        let place = |id| ids.iter().position(|other| *other == id).unwrap();
        queue.all(Tab::Queued).into_iter().map(place).collect()
    };
    queue.shift(&set(&[3, 4]), Move::Up);
    assert_eq!(order(queue), [0, 1, 3, 4, 2]);
    queue.shift(&set(&[0, 1]), Move::Up);
    assert_eq!(order(queue), [0, 1, 3, 4, 2]);
    queue.shift(&set(&[0, 3]), Move::Down);
    assert_eq!(order(queue), [1, 0, 4, 3, 2]);
    queue.shift(&set(&[2, 4]), Move::First);
    assert_eq!(order(queue), [4, 2, 1, 0, 3]);
    queue.shift(&set(&[4]), Move::Last);
    assert_eq!(order(queue), [2, 1, 0, 3, 4]);
    queue.hold(&set(&[2]), true);
    let taken = queue.take(|_| Now::Yes).unwrap();
    assert_eq!(taken, ids[1]);
    queue.remove(&set(&[0, 1, 3]));
    // The one that runs stays until it is stopped.
    assert_eq!(order(queue), [1, 2, 4]);
    assert_eq!((queue.totals().files, queue.totals().bytes), (3, 30));

    // A session that leads elsewhere now keeps its password.
    let saved = Session {
        id: "s".into(),
        save_password: true,
        ..session
    };
    let key = queue.server(&saved);
    queue.sync_sessions(&[Session {
        host: "other".into(),
        ..saved.clone()
    }]);
    let server = &queue.servers[&key];
    assert_eq!((server.id.as_str(), server.save_password), ("", false));
}
