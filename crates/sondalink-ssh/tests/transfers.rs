//! Transfers over SFTP: with a server in this process that cuts the line,
//! and measured with a real one.
//!
//! ```sh
//! docker compose -f tests/docker-compose.yml up -d --build
//! cargo test --release -p sondalink-ssh --test transfers -- --ignored --nocapture
//! ```

mod common;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use common::{key, Desk};
use russh::server::{Auth as Reply, ChannelOpenHandle, Msg, Session as Served};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{
    Attrs, Data, FileAttributes, Handle, OpenFlags, SftpHandle, SftpString, Status, StatusCode,
};
use sondalink_core::config::TransferConfig;
use sondalink_core::connect::Typed;
use sondalink_core::session::Session;
use sondalink_core::transfer::{Direction, Summary, Transfers, Wanted};
use sondalink_core::worker::{Event, Worker};
use sondalink_ssh::Ssh;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

type Disk = Arc<Mutex<BTreeMap<Vec<u8>, Vec<u8>>>>;

/// It gives less than it is asked for, as some do.
const MOST_READ: usize = 10_000;

struct Files {
    disk: Disk,
    open: HashMap<Vec<u8>, Vec<u8>>,
}

impl Files {
    fn attributes(&self, path: &[u8]) -> Result<FileAttributes, StatusCode> {
        let disk = self.disk.lock().unwrap();
        let file = disk.get(path).ok_or(StatusCode::NoSuchFile)?;
        Ok(FileAttributes {
            size: Some(file.len() as u64),
            permissions: Some(0o100_644),
            mtime: Some(1_700_000_000),
            ..FileAttributes::empty()
        })
    }

    fn path(&self, handle: &SftpHandle) -> Result<Vec<u8>, StatusCode> {
        let path = self.open.get(handle.as_ref() as &[u8]);
        path.cloned().ok_or(StatusCode::Failure)
    }
}

fn done(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

impl russh_sftp::server::Handler for Files {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn open(
        &mut self,
        id: u32,
        path: SftpString,
        flags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        let path = path.as_bytes().to_vec();
        {
            let mut disk = self.disk.lock().unwrap();
            let there = disk.contains_key(&path);
            // Without a reason, as in version 3 of the protocol.
            if there && flags.contains(OpenFlags::EXCLUDE) {
                return Err(StatusCode::Failure);
            }
            if !there && !flags.contains(OpenFlags::CREATE) {
                return Err(StatusCode::NoSuchFile);
            }
            if !there || flags.contains(OpenFlags::TRUNCATE) {
                disk.insert(path.clone(), Vec::new());
            }
        }
        let handle = format!("{id}").into_bytes();
        self.open.insert(handle.clone(), path);
        let handle = SftpHandle::from(handle);
        Ok(Handle { id, handle })
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        let path = self.path(&handle)?;
        let disk = self.disk.lock().unwrap();
        let file = &disk[&path];
        let from = usize::try_from(offset).unwrap();
        if from >= file.len() {
            return Err(StatusCode::Eof);
        }
        let to = (from + (len as usize).min(MOST_READ)).min(file.len());
        let data = file[from..to].to_vec();
        Ok(Data { id, data })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        let path = self.path(&handle)?;
        let mut disk = self.disk.lock().unwrap();
        let file = disk.get_mut(&path).unwrap();
        let from = usize::try_from(offset).unwrap();
        let to = from + data.len();
        file.resize(file.len().max(to), 0);
        file[from..to].copy_from_slice(&data);
        Ok(done(id))
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, StatusCode> {
        let attrs = self.attributes(&self.path(&handle)?)?;
        Ok(Attrs { id, attrs })
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        let attrs = self.attributes(path.as_bytes())?;
        Ok(Attrs { id, attrs })
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        self.lstat(id, path).await
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, StatusCode> {
        self.open.remove(handle.as_ref() as &[u8]);
        Ok(done(id))
    }
}

struct Server {
    disk: Disk,
    channels: HashMap<ChannelId, Channel<Msg>>,
}

impl russh::server::Handler for Server {
    type Error = russh::Error;

    async fn auth_none(&mut self, _user: &str) -> Result<Reply, Self::Error> {
        Ok(Reply::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Served,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        _name: &str,
        session: &mut Served,
    ) -> Result<(), Self::Error> {
        let channel = self.channels.remove(&id).unwrap();
        session.channel_success(id)?;
        let files = Files {
            disk: self.disk.clone(),
            open: HashMap::new(),
        };
        russh_sftp::server::run(channel.into_stream(), files).await;
        Ok(())
    }
}

/// Carries bytes until `left` of them went through; the next connection
/// has as many as it wants.
async fn serve(listener: TcpListener, disk: Disk, left: Arc<AtomicU64>) {
    let mut config = russh::server::Config::default();
    config.keys = vec![key(1)];
    let config = Arc::new(config);
    loop {
        let (socket, _) = listener.accept().await.unwrap();
        let (near, far) = tokio::io::duplex(1 << 20);
        let (config, left) = (config.clone(), left.clone());
        let server = Server {
            disk: disk.clone(),
            channels: HashMap::new(),
        };
        tokio::spawn(async move {
            if let Ok(session) = russh::server::run_stream(config, far, server).await {
                let _ = session.await;
            }
        });
        tokio::spawn(async move {
            let (mut from_client, mut to_client) = socket.into_split();
            let (mut from_server, mut to_server) = tokio::io::split(near);
            let limited = |bytes: usize| {
                let before = left.load(Ordering::SeqCst);
                let after = before.saturating_sub(bytes as u64);
                left.store(after, Ordering::SeqCst);
                if after == 0 {
                    left.store(u64::MAX, Ordering::SeqCst);
                    return false;
                }
                true
            };
            let (mut up, mut down) = (vec![0; 65536], vec![0; 65536]);
            loop {
                let sent = tokio::select! {
                    Ok(read) = from_client.read(&mut up) => {
                        read > 0 && limited(read) && to_server.write_all(&up[..read]).await.is_ok()
                    }
                    Ok(read) = from_server.read(&mut down) => {
                        read > 0 && limited(read) && to_client.write_all(&down[..read]).await.is_ok()
                    }
                    else => false,
                };
                if !sent {
                    break;
                }
            }
        });
    }
}

/// SondaLink without a window.
struct App {
    events: mpsc::Receiver<Event>,
    transfers: Transfers,
    worker: Worker,
    session: Session,
}

impl App {
    fn new(desk: &Desk, port: u16, connections: u32) -> Self {
        let (sender, events) = mpsc::channel();
        let listener = move |event| {
            let _ = sender.send(event);
        };
        let known_hosts = Some(desk.known_hosts());
        let worker =
            Worker::start(Arc::new(Ssh), desk.store.clone(), known_hosts, listener).unwrap();
        let settings = TransferConfig {
            connections,
            ..TransferConfig::default()
        };
        let transfers = worker.transfers(None, settings).unwrap();
        let session = Session {
            host: "127.0.0.1".into(),
            port,
            user: "me".into(),
            ..Session::default()
        };
        Self {
            events,
            transfers,
            worker,
            session,
        }
    }

    fn add(&self, direction: Direction, here: &Path, there: &str, name: &str) {
        let here = std::path::absolute(here).unwrap().display().to_string();
        let (from, to) = match direction {
            Direction::Upload => (here, there.to_owned()),
            Direction::Download => (there.to_owned(), here),
        };
        let wanted = Wanted {
            direction,
            from,
            name: name.into(),
            to,
            size: None,
        };
        let typed = Typed::new(&self.session, "pw".into());
        self.transfers.add(&self.session, typed, vec![wanted]);
    }

    /// Waits for the end, and looks at everything on the way.
    fn finish(&self, mut look: impl FnMut(&Summary)) -> Summary {
        loop {
            match self.events.recv_timeout(Duration::from_secs(120)).unwrap() {
                Event::Transfers(summary) => {
                    look(&summary);
                    // An event may be older than what was added last.
                    if summary.queued == 0 && self.transfers.summary().queued == 0 {
                        return *summary;
                    }
                }
                // A new server key.
                Event::Asked { id, .. } => self.worker.answer(id, Some(Default::default())),
                _ => {}
            }
        }
    }
}

fn bytes(size: usize) -> Vec<u8> {
    let mut state = 7_u32;
    let next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    };
    std::iter::repeat_with(next).take(size).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_line_costs_nothing_that_arrived() {
    let content = bytes(3_000_000);
    for direction in [Direction::Upload, Direction::Download] {
        let desk = Desk::new();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        desk.trust(port, 1);
        let disk = Disk::default();
        let here = desk.dir.path().join("here");
        std::fs::create_dir(&here).unwrap();
        match direction {
            Direction::Upload => std::fs::write(here.join("f"), &content).unwrap(),
            Direction::Download => {
                disk.lock().unwrap().insert(b"/f".to_vec(), content.clone());
            }
        }
        let left = Arc::new(AtomicU64::new(2_000_000));
        tokio::spawn(serve(listener, disk.clone(), left.clone()));
        let app = App::new(&desk, port, 1);
        app.add(direction, &here, "/", "f");
        let mut lost = 0;
        let mut kept = 0;
        let summary = tokio::task::block_in_place(|| {
            app.finish(|summary| {
                if !summary.problems.is_empty() {
                    lost += 1;
                    let rows = app
                        .transfers
                        .rows(sondalink_core::transfer::Tab::Queued, 0, 1);
                    kept = rows.first().map_or(kept, |row| row.done.max(kept));
                }
            })
        });
        assert_eq!((summary.done, summary.failed), (1, 0));
        assert!(lost > 0 && kept > 500_000, "{lost} {kept}");
        let arrived = match direction {
            Direction::Upload => disk.lock().unwrap()[&b"/f"[..]].clone(),
            Direction::Download => std::fs::read(here.join("f")).unwrap(),
        };
        assert!(arrived == content, "{direction:?}");
        assert_eq!(std::fs::read_dir(&here).unwrap().count(), 1);
    }
}

/// The folder with what is measured: a file `big` and a folder `small`.
fn measured() -> PathBuf {
    let folder = std::env::var_os("SONDALINK_SPEED").map_or_else(
        || std::env::temp_dir().join("sondalink-speed"),
        PathBuf::from,
    );
    let small = folder.join("small");
    if !small.exists() {
        std::fs::create_dir_all(&small).unwrap();
        for number in 0..10_000 {
            std::fs::write(small.join(format!("{number}.txt")), bytes(number % 4096)).unwrap();
        }
    }
    let megabytes: usize = std::env::var("SONDALINK_SPEED_MB").map_or(2048, |v| v.parse().unwrap());
    let big = folder.join("big");
    if std::fs::metadata(&big).map_or(0, |m| m.len()) != (megabytes as u64) << 20 {
        use std::io::Write as _;
        let mut file = std::fs::File::create(&big).unwrap();
        let mut piece = bytes(1 << 20);
        for number in 0..megabytes {
            // No two pieces are the same, so that a mix-up shows.
            piece[..8].copy_from_slice(&(number as u64).to_le_bytes());
            file.write_all(&piece).unwrap();
        }
    }
    folder
}

/// `SONDALINK_SPEED_WHAT` is `big` or `small`; the server keeps the result
/// in `/tmp/speed`, and this computer in `back`.
#[test]
#[ignore = "measures, needs tests/docker-compose.yml"]
fn speed() {
    let what = std::env::var("SONDALINK_SPEED_WHAT").unwrap_or_else(|_| "big".into());
    let folder = measured();
    let back = folder.join("back");
    let _ = std::fs::remove_dir_all(&back);
    std::fs::create_dir(&back).unwrap();
    let desk = Desk::new();
    let app = App::new(&desk, 2201, 2);
    for (direction, here) in [(Direction::Upload, &folder), (Direction::Download, &back)] {
        let start = Instant::now();
        app.add(direction, here, "/tmp/speed", &what);
        let summary = app.finish(|_| {});
        let seconds = start.elapsed().as_secs_f64();
        assert_eq!((summary.failed, summary.asking), (0, 0));
        #[allow(clippy::cast_precision_loss)]
        let megabytes = summary.totals.bytes as f64 / f64::from(1 << 20);
        println!(
            "{direction:?} {what}: {} files, {megabytes:.0} MB, {seconds:.1} s, {:.0} MB/s",
            summary.totals.files,
            megabytes / seconds
        );
    }
}
