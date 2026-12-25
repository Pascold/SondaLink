//! Transfers in the background: a queue, connections of its own and a
//! summary of it all for the window, a few times a second.
//!
//! The connections are not those of terminals and panels, so that a large
//! file does not slow down typing. They are used for one file after
//! another, and small files share them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::config::TransferConfig;
use crate::connect::{ConnectError, ErrorKind};
use crate::files::local::LocalFs;
use crate::files::{FileError, FileErrorKind, Kind, Meta, RemoteFs};
use crate::secrets::Secret;
use crate::session::{Protocol, Session};
use crate::worker::{Event, RequestId, Shared, SharedLink, Target};

mod copy;
mod queue;
mod store;
#[cfg(test)]
mod tests;

pub use copy::Conflict;
use copy::{Limiter, Outcome, Progress, Work};
use queue::{is_lost, Now, Queue};
pub use queue::{Decision, Direction, Failure, Item, ItemId, Move, State, Tab, Totals};
use store::Store;

/// Requests of transfers start here; those of the window are smaller. It
/// is still a whole number in JavaScript.
pub const FIRST_REQUEST: RequestId = 1 << 50;

/// How often the window hears about running transfers.
const TICK: Duration = Duration::from_millis(200);
/// The speed is that of the last few ticks.
const SAMPLES: usize = 15;
/// What one connection carries at the same time: one large file, or this
/// many small ones. A small file mostly waits for answers.
const LOAD: u32 = 8;
const SMALL: u64 = 256 * 1024;
/// A connection without work is closed after this time.
const IDLE: Duration = Duration::from_secs(30);
/// Connecting again is given up after this many times.
const MOST_TRIES: u32 = 10;
const LONGEST_PAUSE: Duration = Duration::from_secs(60);

/// A file or folder the user wants to copy.
#[derive(Debug, Clone)]
pub struct Wanted {
    pub direction: Direction,
    /// The folder it is in.
    pub from: String,
    pub name: String,
    /// The folder it goes to.
    pub to: String,
    /// As it was seen last. It only tells how many files go at once; the
    /// file is looked at again before it is copied.
    pub size: Option<u64>,
}

/// A running item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Moving {
    pub id: ItemId,
    pub done: u64,
    /// Bytes a second.
    pub speed: u64,
}

/// A line of the queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: ItemId,
    pub direction: Direction,
    pub name: String,
    pub from: Arc<str>,
    pub to: Arc<str>,
    pub server: String,
    pub folder: bool,
    pub size: Option<u64>,
    pub state: State,
    pub error: Option<FileError>,
    /// How far it got before.
    pub done: u64,
}

/// A name that is taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    pub id: ItemId,
    pub direction: Direction,
    pub name: String,
    pub to: Arc<str>,
    pub source: Meta,
    pub target: Meta,
    /// How many more of the same batch wait.
    pub more: usize,
}

/// A server the queue cannot go on with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub server: String,
    pub error: ConnectError,
    /// Seconds until the next try, `None` if the user has to start it.
    pub again_in: Option<u64>,
}

/// A folder that got something new.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Touched {
    pub direction: Direction,
    pub folder: Arc<str>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// The lines changed if this did.
    pub version: u64,
    pub paused: bool,
    /// Another SondaLink keeps the queue; this one is forgotten at the end.
    pub unsaved: bool,
    pub queued: usize,
    pub asking: usize,
    pub failed: usize,
    pub done: usize,
    pub connections: usize,
    pub connecting: bool,
    pub totals: Totals,
    pub speed: u64,
    pub moving: Vec<Moving>,
    pub question: Option<Taken>,
    pub problems: Vec<Problem>,
    pub touched: Vec<Touched>,
}

/// A connection that carries files.
struct Lane {
    id: u64,
    server: u32,
    fs: Arc<dyn RemoteFs>,
    link: Arc<SharedLink>,
    load: u32,
    since: Instant,
}

/// A new connection, its files, and whether its password was saved.
type Opened = (Arc<SharedLink>, Arc<dyn RemoteFs>, bool);

/// Why a running item is stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// It goes back into the queue.
    Pause,
    /// It is not wanted any more.
    Remove,
}

struct Running {
    lane: u64,
    cost: u32,
    /// Where it is written, as the system tells names apart.
    target: String,
    progress: Arc<Progress>,
    stop: Arc<Notify>,
    stopped: Option<Stop>,
    speed: Speed,
}

#[derive(Default)]
struct Speed {
    samples: VecDeque<(Instant, u64)>,
}

impl Speed {
    fn at(&mut self, now: Instant, bytes: u64) -> u64 {
        self.samples.push_back((now, bytes));
        if self.samples.len() > SAMPLES {
            self.samples.pop_front();
        }
        let Some(&(from, before)) = self.samples.front() else {
            return 0;
        };
        let millis = u64::try_from((now - from).as_millis()).unwrap_or(u64::MAX);
        match millis {
            0 => 0,
            millis => bytes.saturating_sub(before).saturating_mul(1000) / millis,
        }
    }
}

/// What is known about a server while the program runs.
#[derive(Default)]
struct Server {
    typed: Option<Secret>,
    opening: bool,
    /// It refused more connections than this.
    most: Option<usize>,
    tries: u32,
    again_at: Option<Instant>,
    problem: Option<ConnectError>,
}

#[derive(Default)]
struct Engine {
    queue: Queue,
    paused: bool,
    settings: TransferConfig,
    lanes: Vec<Lane>,
    next_lane: u64,
    servers: HashMap<u32, Server>,
    running: HashMap<ItemId, Running>,
    touched: HashSet<Touched>,
    /// Bytes that went through since the start.
    moved: u64,
    speed: Speed,
    /// The queue has to be saved.
    dirty: bool,
}

struct Hub {
    shared: Arc<Shared>,
    runtime: tokio::runtime::Handle,
    engine: Mutex<Engine>,
    /// Something changed that the window shows.
    changed: Notify,
    upload: Limiter,
    download: Limiter,
    store: Option<Store>,
    unsaved: bool,
    ended: AtomicBool,
}

/// The transfers, as the window sees them. Dropping it ends them; the
/// queue stays in its file.
pub struct Transfers {
    hub: Arc<Hub>,
    runtime: Option<tokio::runtime::Runtime>,
}

fn is_transient(error: &ConnectError) -> bool {
    matches!(
        error.kind,
        ErrorKind::HostNotFound
            | ErrorKind::ConnectionRefused
            | ErrorKind::TimedOut
            | ErrorKind::Unreachable
            | ErrorKind::Closed
            | ErrorKind::TooMany
    )
}

fn label(session: &Session) -> String {
    match session.name.is_empty() {
        true => format!("{}@{}", session.user, session.host),
        false => session.name.clone(),
    }
}

/// Folds the case where the system does not tell it apart.
fn same_target(direction: Direction, path: String) -> String {
    let folds = cfg!(any(windows, target_os = "macos"));
    match direction {
        Direction::Download if folds => path.to_lowercase(),
        _ => path,
    }
}

impl Engine {
    fn cost(&self, item: &Item, lane: &Lane) -> u32 {
        let small = item.folder || item.size.is_some_and(|size| size <= SMALL);
        match small && lane.fs.is_shared() {
            true => 1,
            false => LOAD,
        }
    }

    fn connections(&self) -> usize {
        usize::try_from(self.settings.connections).unwrap_or(1)
    }

    fn target_of(&self, item: &Item, lane: &Lane) -> String {
        let to: &dyn RemoteFs = match item.direction {
            Direction::Upload => &*lane.fs,
            Direction::Download => &LocalFs,
        };
        let path = copy::target_name(to, &item.name).and_then(|name| to.join(&item.to, &name));
        // One without a name fails soon, and is in nobody's way.
        let path = path.unwrap_or_else(|_| format!("{}\0{}", item.to, item.id));
        same_target(item.direction, path)
    }

    /// The lane that can take the item now.
    fn lane_for(&self, item: &Item, now: Instant) -> Result<u64, Now> {
        if let Some(server) = self.servers.get(&item.server) {
            if server.problem.is_some() || server.again_at.is_some_and(|at| at > now) {
                return Err(Now::NotThisServer);
            }
        }
        let mut lanes = self.lanes.iter().filter(|lane| lane.server == item.server);
        // The emptiest one, so that files spread over the connections.
        let lane = lanes
            .by_ref()
            .filter(|lane| lane.load + self.cost(item, lane) <= LOAD)
            .min_by_key(|lane| lane.load);
        let Some(lane) = lane else {
            return Err(Now::No);
        };
        let target = self.target_of(item, lane);
        if self.running.values().any(|other| other.target == target) {
            return Err(Now::No);
        }
        Ok(lane.id)
    }

    fn stop(&mut self, id: ItemId, why: Stop) {
        if let Some(running) = self.running.get_mut(&id) {
            // A cancelled one stays cancelled.
            if running.stopped != Some(Stop::Remove) {
                running.stopped = Some(why);
            }
            running.stop.notify_one();
        }
    }
}

impl Hub {
    fn engine(&self) -> MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, engine: &mut Engine) {
        engine.dirty = true;
        self.changed.notify_one();
    }

    /// Starts everything that can start now.
    fn schedule(self: &Arc<Self>, engine: &mut Engine) {
        if engine.paused || self.ended.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        loop {
            let mut queue = std::mem::take(&mut engine.queue);
            let mut lane = None;
            let mut wants = None;
            let taken = queue.take(|item| match engine.lane_for(item, now) {
                Ok(id) => {
                    lane = Some(id);
                    Now::Yes
                }
                Err(why) => {
                    if why == Now::No {
                        wants.get_or_insert(item.server);
                    }
                    why
                }
            });
            engine.queue = queue;
            if let (Some(id), Some(lane)) = (taken, lane) {
                self.start(engine, id, lane);
                continue;
            }
            if let Some(server) = wants {
                self.widen(engine, server);
            }
            break;
        }
        self.change(engine);
    }

    /// Opens one more connection to `server`, if there may be one more.
    fn widen(self: &Arc<Self>, engine: &mut Engine, server: u32) {
        let of_server = engine.lanes.iter().filter(|l| l.server == server).count();
        let opening = engine.servers.values().filter(|s| s.opening).count();
        let state = engine.servers.entry(server).or_default();
        // The first one may ask for a password the others need.
        if state.opening || state.most.is_some_and(|most| of_server >= most) {
            return;
        }
        if engine.lanes.len() + opening >= engine.connections() {
            // One of another server that has nothing to do makes room.
            let idle = engine
                .lanes
                .iter()
                .position(|l| l.server != server && l.load == 0);
            let Some(idle) = idle else { return };
            engine.lanes.remove(idle);
        }
        let Some(session) = engine.queue.servers.get(&server).cloned() else {
            return;
        };
        let first = engine
            .lanes
            .iter()
            .find(|l| l.server == server)
            .map(|l| l.link.clone());
        let state = engine.servers.entry(server).or_default();
        state.opening = true;
        state.again_at = None;
        let target = Target {
            can_remember: !session.id.is_empty(),
            typed: state.typed.clone(),
            session,
        };
        let hub = self.clone();
        self.runtime.spawn(async move {
            let id = target.session.id.clone();
            let request = FIRST_REQUEST + RequestId::from(server);
            let asks = first.is_none();
            let opened = hub.open(request, target, first).await;
            if asks {
                let (result, remembered) = match &opened {
                    Ok((link, _, remembered)) => (Ok(link.link.server().clone()), *remembered),
                    Err(error) => (Err(error.clone()), false),
                };
                // Ends the questions in the window.
                hub.shared.tell_event(Event::Connected {
                    request,
                    session: id,
                    result,
                    remembered,
                });
            }
            hub.opened(server, opened);
        });
    }

    async fn open(
        &self,
        request: RequestId,
        target: Target,
        first: Option<Arc<SharedLink>>,
    ) -> Result<Opened, ConnectError> {
        let runtime = self.runtime.clone();
        let login = self
            .shared
            .bulk_login(request, target, first.is_none(), runtime)
            .await;
        let (link, remembered) = match (login, first) {
            (Ok(login), _) => login,
            // Only the user could log in once more, with a code for
            // example. An SSH connection that is there can carry more.
            (Err(error), Some(first))
                if error.kind == ErrorKind::Cancelled
                    && first.session.protocol == Protocol::Ssh =>
            {
                (first, false)
            }
            (Err(error), _) => return Err(error),
        };
        let fs = link.link.files().await?;
        Ok((link, fs, remembered))
    }

    fn opened(self: &Arc<Self>, server: u32, opened: Result<Opened, ConnectError>) {
        let mut engine = self.engine();
        let engine = &mut *engine;
        let of_server = engine.lanes.iter().filter(|l| l.server == server).count();
        let state = engine.servers.entry(server).or_default();
        state.opening = false;
        match opened {
            Ok((link, fs, _)) => {
                state.problem = None;
                if link.typed.is_some() {
                    state.typed.clone_from(&link.typed);
                }
                engine.next_lane += 1;
                engine.lanes.push(Lane {
                    id: engine.next_lane,
                    server,
                    fs,
                    link,
                    load: 0,
                    since: Instant::now(),
                });
            }
            Err(error) if of_server > 0 => {
                tracing::info!("no more than {of_server} connections: {error}");
                state.most = Some(of_server);
            }
            Err(error) => self.failed_to_connect(state, error),
        }
        self.schedule(engine);
    }

    /// Tries again later, or leaves it to the user.
    fn failed_to_connect(self: &Arc<Self>, server: &mut Server, error: ConnectError) {
        tracing::warn!("transfers: {error}");
        server.tries += 1;
        if is_transient(&error) && server.tries <= MOST_TRIES {
            let pause = Duration::from_secs(1 << server.tries.min(6)).min(LONGEST_PAUSE);
            server.again_at = Some(Instant::now() + pause);
            let hub = self.clone();
            self.runtime.spawn(async move {
                tokio::time::sleep(pause).await;
                hub.schedule(&mut hub.engine());
            });
        } else {
            server.typed = None;
        }
        server.problem = match server.again_at {
            Some(_) => None,
            None => Some(error),
        };
    }

    fn start(self: &Arc<Self>, engine: &mut Engine, id: ItemId, lane_id: u64) {
        let Some(item) = engine.queue.item(id).cloned() else {
            return;
        };
        let Some(index) = engine.lanes.iter().position(|l| l.id == lane_id) else {
            return;
        };
        let Some(lane) = engine.lanes.get(index) else {
            return;
        };
        let cost = engine.cost(&item, lane);
        let target = engine.target_of(&item, lane);
        let fs = lane.fs.clone();
        // A rule for all must not make one file of two that only look the
        // same to this system.
        let alone = engine
            .queue
            .claim(&target, &format!("{}\0{}", item.from, item.name));
        let decision = item
            .decision
            .or_else(|| engine.queue.rule(item.batch).filter(|_| alone));
        if let Some(lane) = engine.lanes.get_mut(index) {
            lane.load += cost;
        }
        let progress = Arc::new(Progress::default());
        let stop = Arc::new(Notify::new());
        let running = Running {
            lane: lane_id,
            cost,
            target,
            progress: progress.clone(),
            stop: stop.clone(),
            stopped: None,
            speed: Speed::default(),
        };
        engine.running.insert(id, running);
        let hub = self.clone();
        self.runtime.spawn(async move {
            hub.run(item, fs, decision, progress, stop).await;
        });
    }

    async fn run(
        self: Arc<Self>,
        item: Item,
        fs: Arc<dyn RemoteFs>,
        decision: Option<Decision>,
        progress: Arc<Progress>,
        stop: Arc<Notify>,
    ) {
        let id = item.id;
        let (from, to, limiter): (&dyn RemoteFs, &dyn RemoteFs, _) = match item.direction {
            Direction::Upload => (&LocalFs, &*fs, &self.upload),
            Direction::Download => (&*fs, &LocalFs, &self.download),
        };
        let source = match from.join(&item.from, &item.name) {
            Ok(source) => source,
            Err(error) => return self.ended(id, Some(Err(error))).await,
        };
        let known = Meta {
            kind: Kind::File,
            size: item.size,
            modified: item.modified,
            mode: None,
        };
        let work = async {
            let mut folder = item.folder;
            if item.top && item.started.is_none() {
                let meta = from.stat_target(&source).await?;
                folder = meta.kind == Kind::Folder;
                self.engine().queue.set_size(id, meta.size);
            }
            if folder {
                let looked =
                    copy::look_into(from, to, &source, &item.to, &item.name, item.top).await?;
                self.found(&item, &source, looked);
                return Ok(Outcome::Done(0));
            }
            let work = Work {
                direction: item.direction,
                from,
                to,
                source,
                folder: &item.to,
                name: &item.name,
                known: (!item.top && item.size.is_some()).then_some(known),
                decision,
                started: item.started.clone(),
                again: item.again,
                progress: &progress,
                limiter,
            };
            work.copy().await
        };
        let result = tokio::select! {
            result = work => Some(result),
            () = stop.notified() => None,
        };
        if result.is_none() && self.is_removed(id) {
            if let Some(started) = progress.started().or(item.started) {
                let cleaning = copy::clean_up(to, &started);
                let _ = tokio::time::timeout(Duration::from_secs(10), cleaning).await;
            }
        }
        self.ended(id, result).await;
    }

    fn is_removed(&self, id: ItemId) -> bool {
        let engine = self.engine();
        let running = engine.running.get(&id);
        running.is_some_and(|running| running.stopped == Some(Stop::Remove))
    }

    /// Adds what a folder has in it. The folder itself is done in the same
    /// moment, so a saved queue never has both or neither.
    fn found(&self, folder: &Item, source: &str, looked: (String, Vec<copy::Found>)) {
        let (target, found) = looked;
        let (from, to): (Arc<str>, Arc<str>) = (source.into(), target.into());
        let mut engine = self.engine();
        let engine = &mut *engine;
        engine.queue.set_folder(folder.id);
        for found in found {
            let item = Item {
                id: 0,
                server: folder.server,
                batch: folder.batch,
                direction: folder.direction,
                from: from.clone(),
                to: to.clone(),
                name: found.name,
                folder: found.meta.kind == Kind::Folder,
                size: found.meta.size.filter(|_| found.meta.kind == Kind::File),
                modified: found.meta.modified,
                top: false,
                decision: None,
                started: None,
                again: folder.again,
                held: false,
                failure: None,
                conflict: None,
                skipped: false,
            };
            match found.problem {
                Some(error) => engine.queue.add_failed(item, error),
                None => {
                    engine.queue.add(item);
                }
            }
        }
        engine.touched.insert(Touched {
            direction: folder.direction,
            folder: folder.to.clone(),
        });
        // It may still be stopped before it is told to have ended; it must
        // not be looked into twice then.
        engine.queue.finish(folder.id, false);
        self.change(engine);
    }

    /// An item is not running any more.
    async fn ended(self: &Arc<Self>, id: ItemId, result: Option<Result<Outcome, FileError>>) {
        // A lost connection ends every file on it; the reason is asked for
        // only once.
        let mut engine = self.engine();
        let engine = &mut *engine;
        let Some(running) = engine.running.remove(&id) else {
            return;
        };
        let done = running.progress.done.load(Ordering::Relaxed);
        let before = engine.queue.item(id).and_then(|item| item.started.as_ref());
        let before = before.map_or(0, |started| started.written);
        engine.moved += done.saturating_sub(before);
        let lane = engine.lanes.iter_mut().find(|lane| lane.id == running.lane);
        let server = lane.map(|lane| {
            lane.load = lane.load.saturating_sub(running.cost);
            lane.since = Instant::now();
            lane.server
        });
        if done > before {
            if let Some(server) = server.and_then(|server| engine.servers.get_mut(&server)) {
                server.tries = 0;
            }
        }
        if let (Some(started), Some(item)) = (running.progress.started(), engine.queue.item_mut(id))
        {
            item.started = Some(started);
        }
        // One stopped in its last moment is done all the same.
        let result = match (running.stopped, result) {
            (_, Some(Ok(outcome))) => Some(Ok(outcome)),
            (Some(_), _) => None,
            (None, result) => result,
        };
        match result {
            Some(Ok(Outcome::Done(size))) => {
                if let Some(item) = engine.queue.item(id).cloned() {
                    engine.queue.set_size(id, Some(size));
                    engine.queue.finish(id, false);
                    engine.touched.insert(Touched {
                        direction: item.direction,
                        folder: item.to,
                    });
                }
            }
            Some(Ok(Outcome::Skipped)) => engine.queue.finish(id, true),
            Some(Ok(Outcome::Ask(conflict))) => engine.queue.ask(id, conflict),
            Some(Err(error)) if is_lost(&error) => {
                engine.queue.put_back(id);
                let index = engine.lanes.iter().position(|l| l.id == running.lane);
                if let Some(index) = index {
                    let lane = engine.lanes.remove(index);
                    let others = engine.lanes.iter().any(|l| l.server == lane.server);
                    if !others {
                        let error = ConnectError::new(ErrorKind::Closed, error.detail);
                        let state = engine.servers.entry(lane.server).or_default();
                        self.failed_to_connect(state, error);
                    }
                }
            }
            Some(Err(error)) => {
                tracing::warn!("a transfer failed: {error}");
                // Every other file would fail too.
                engine.paused |= error.kind == FileErrorKind::NoSpace;
                engine.queue.fail(id, error);
            }
            None => {
                match running.stopped {
                    Some(Stop::Remove) => engine.queue.drop_running(id),
                    _ => engine.queue.put_back(id),
                }
                // An FTP server may still be sending the file, or hang up
                // because nobody takes it. A new connection knows nothing
                // of that.
                let lanes = &mut engine.lanes;
                lanes.retain(|lane| lane.id != running.lane || lane.fs.is_shared());
            }
        }
        self.schedule(engine);
    }

    fn summary(&self) -> Summary {
        let mut engine = self.engine();
        let engine = &mut *engine;
        let now = Instant::now();
        let queue = &engine.queue;
        let mut totals = queue.totals();
        let mut moved = engine.moved;
        let mut moving = Vec::with_capacity(engine.running.len());
        for id in queue.running() {
            let Some(running) = engine.running.get_mut(id) else {
                continue;
            };
            let started = queue.item(*id).and_then(|item| item.started.as_ref());
            let before = started.map_or(0, |started| started.written);
            let done = match running.progress.started() {
                Some(_) => running.progress.done.load(Ordering::Relaxed),
                // Still looking at what is there.
                None => before,
            };
            moved += done.saturating_sub(before);
            totals.bytes_done += done;
            moving.push(Moving {
                id: *id,
                done,
                speed: running.speed.at(now, done),
            });
        }
        // Time without transfers does not count.
        let idle = moving.is_empty()
            && engine
                .speed
                .samples
                .back()
                .is_none_or(|last| last.1 == moved);
        let speed = if idle {
            engine.speed = Speed::default();
            0
        } else {
            engine.speed.at(now, moved)
        };
        // A file may have grown.
        totals.bytes = totals.bytes.max(totals.bytes_done);
        let question = queue.question().map(|(item, conflict, more)| Taken {
            id: item.id,
            direction: item.direction,
            name: item.name.clone(),
            to: item.to.clone(),
            source: conflict.source,
            target: conflict.target,
            more,
        });
        let problems = engine.servers.iter().filter_map(|(key, server)| {
            let session = queue.servers.get(key)?;
            let again_in = server
                .again_at
                .and_then(|at| at.checked_duration_since(now));
            let error = match (&server.problem, again_in) {
                (Some(error), _) => error.clone(),
                (None, Some(_)) => ConnectError::new(ErrorKind::Closed, ""),
                (None, None) => return None,
            };
            Some(Problem {
                server: label(session),
                error,
                again_in: again_in.map(|left| left.as_secs() + 1),
            })
        });
        Summary {
            version: queue.version,
            paused: engine.paused,
            unsaved: self.unsaved,
            queued: queue.count_of(Tab::Queued),
            asking: queue.asking(),
            failed: queue.count_of(Tab::Failed),
            done: queue.count_of(Tab::Done),
            connections: engine.lanes.len(),
            connecting: engine.servers.values().any(|server| server.opening),
            totals,
            speed,
            moving,
            question,
            problems: problems.collect(),
            touched: engine.touched.drain().collect(),
        }
    }

    /// Tells the window what changed, but not too often.
    async fn tell(self: Arc<Self>) {
        let mut last = Summary::default();
        loop {
            let busy = !last.moving.is_empty() || !last.problems.is_empty();
            if !busy {
                self.changed.notified().await;
            }
            let summary = self.summary();
            if summary != last {
                let event = Event::Transfers(Box::new(summary.clone()));
                self.shared.tell_event(event);
            }
            last = summary;
            last.touched.clear();
            self.close_idle();
            tokio::time::sleep(TICK).await;
        }
    }

    fn close_idle(self: &Arc<Self>) {
        let mut engine = self.engine();
        let engine = &mut *engine;
        let now = Instant::now();
        engine
            .lanes
            .retain(|lane| lane.load > 0 || now - lane.since < IDLE);
        let used: HashSet<u32> = engine.lanes.iter().map(|lane| lane.server).collect();
        // Without a connection there is no reason to keep a password.
        for (key, server) in &mut engine.servers {
            if !used.contains(key) && !server.opening && engine.queue.is_idle() {
                server.typed = None;
                server.most = None;
            }
        }
        if !engine.lanes.is_empty() && engine.running.is_empty() {
            let hub = self.clone();
            // Looks again once they are old enough.
            self.runtime.spawn(async move {
                tokio::time::sleep(IDLE).await;
                hub.changed.notify_one();
            });
        }
    }

    /// Writes the queue to its file while it changes. A crash loses the
    /// last moments, and what they did is found again by size and date.
    async fn save(self: Arc<Self>) {
        let mut pause = Duration::from_secs(1);
        loop {
            tokio::time::sleep(pause).await;
            let started = Instant::now();
            let hub = self.clone();
            let _ = tokio::task::spawn_blocking(move || hub.save_now()).await;
            // A long queue is written less often.
            pause = (started.elapsed() * 20).clamp(Duration::from_secs(1), Duration::from_secs(30));
        }
    }

    /// Blocks.
    fn save_now(&self) {
        let Some(store) = &self.store else { return };
        let saved = {
            let mut engine = self.engine();
            let engine = &mut *engine;
            if !std::mem::take(&mut engine.dirty) && engine.running.is_empty() {
                return;
            }
            let mut saved = engine.queue.save();
            saved.set_started(|id| engine.running.get(&id)?.progress.started());
            saved
        };
        if let Err(error) = store.write(&saved) {
            tracing::error!("the queue is not saved: {error}");
        }
    }
}

impl Transfers {
    pub(crate) fn start(
        shared: Arc<Shared>,
        file: Option<PathBuf>,
        settings: TransferConfig,
    ) -> std::io::Result<Self> {
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 4));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(threads)
            .thread_name("sondalink-transfer")
            .enable_all()
            .build()?;
        let (store, queue) = match file.map(Store::open) {
            Some(Ok((store, queue))) => (Some(store), queue),
            Some(Err(error)) => {
                tracing::warn!("the queue is not kept: {error}");
                (None, Queue::default())
            }
            None => (None, Queue::default()),
        };
        let engine = Engine {
            // What is left of the last time waits for the user.
            paused: !queue.is_idle(),
            queue,
            ..Engine::default()
        };
        let transfers = Self {
            hub: Arc::new(Hub {
                shared,
                runtime: runtime.handle().clone(),
                engine: Mutex::new(engine),
                changed: Notify::new(),
                upload: Limiter::default(),
                download: Limiter::default(),
                unsaved: store.is_none(),
                store,
                ended: AtomicBool::new(false),
            }),
            runtime: Some(runtime),
        };
        transfers.set(settings);
        transfers.hub.runtime.spawn(transfers.hub.clone().tell());
        transfers.hub.runtime.spawn(transfers.hub.clone().save());
        Ok(transfers)
    }

    pub fn set(&self, settings: TransferConfig) {
        let settings = settings.sane();
        let rate = |limit: u32| u64::from(limit) * 1024;
        let hub = &self.hub;
        hub.upload
            .rate
            .store(rate(settings.upload_limit), Ordering::Relaxed);
        hub.download
            .rate
            .store(rate(settings.download_limit), Ordering::Relaxed);
        let mut engine = hub.engine();
        engine.settings = settings;
        // Those too many close when their file is done.
        hub.schedule(&mut engine);
    }

    /// Adds files and folders of one server to the queue. `typed` is the
    /// password of a connection to it that is open.
    pub fn add(&self, session: &Session, typed: Option<Secret>, wanted: Vec<Wanted>) {
        let hub = &self.hub;
        let mut engine = hub.engine();
        let engine = &mut *engine;
        if engine.queue.is_idle() {
            engine.paused = false;
        }
        let server = engine.queue.server(session);
        let batch = engine.queue.new_batch();
        let state = engine.servers.entry(server).or_default();
        // The user is here: another try is worth it.
        *state = Server {
            typed: typed.or_else(|| state.typed.take()),
            opening: state.opening,
            most: state.most,
            ..Server::default()
        };
        for wanted in wanted {
            engine.queue.add(Item {
                id: 0,
                server,
                batch,
                direction: wanted.direction,
                from: wanted.from.into(),
                to: wanted.to.into(),
                name: wanted.name,
                folder: false,
                size: wanted.size,
                modified: None,
                top: true,
                decision: None,
                started: None,
                again: false,
                held: false,
                failure: None,
                conflict: None,
                skipped: false,
            });
        }
        hub.schedule(engine);
    }

    /// Stops everything, or lets it go on.
    pub fn pause(&self, paused: bool) {
        let hub = &self.hub;
        let mut engine = hub.engine();
        let engine = &mut *engine;
        engine.paused = paused;
        if paused {
            for id in engine.queue.running().to_vec() {
                engine.stop(id, Stop::Pause);
            }
        } else {
            for server in engine.servers.values_mut() {
                server.problem = None;
                server.again_at = None;
                server.tries = 0;
                server.most = None;
            }
        }
        hub.schedule(engine);
        hub.change(engine);
    }

    /// Takes items out of the lists, and stops those that run.
    pub fn remove(&self, ids: &HashSet<ItemId>) {
        let hub = &self.hub;
        let mut engine = hub.engine();
        let engine = &mut *engine;
        // A file waiting to go on has a part beside its target.
        let parts: Vec<String> = ids
            .iter()
            .filter(|id| !engine.running.contains_key(id))
            .filter_map(|id| engine.queue.item(*id))
            .filter(|item| item.direction == Direction::Download)
            .filter_map(|item| item.started.as_ref())
            .filter(|started| started.part)
            .map(|started| started.target.clone())
            .collect();
        hub.runtime.spawn(async move {
            for part in parts {
                if let Err(error) = LocalFs.remove_file(&part).await {
                    tracing::debug!("a part stays: {error}");
                }
            }
        });
        for id in ids {
            engine.stop(*id, Stop::Remove);
        }
        engine.queue.remove(ids);
        // Nobody needs the password any more it may just ask for.
        for (server, state) in &engine.servers {
            if state.opening && !engine.queue.servers.contains_key(server) {
                let request = FIRST_REQUEST + RequestId::from(*server);
                hub.shared.forget_questions(request);
            }
        }
        hub.schedule(engine);
        hub.change(engine);
    }

    /// Holds items back while others go on, or lets them go on.
    pub fn hold(&self, ids: &HashSet<ItemId>, held: bool) {
        let hub = &self.hub;
        let mut engine = hub.engine();
        let engine = &mut *engine;
        engine.queue.hold(ids, held);
        if held {
            for id in ids {
                engine.stop(*id, Stop::Pause);
            }
        }
        hub.schedule(engine);
        hub.change(engine);
    }

    pub fn retry(&self, ids: &HashSet<ItemId>) {
        let hub = &self.hub;
        let mut engine = hub.engine();
        let engine = &mut *engine;
        if engine.queue.is_idle() {
            engine.paused = false;
        }
        engine.queue.retry(ids);
        hub.schedule(engine);
        hub.change(engine);
    }

    pub fn shift(&self, ids: &HashSet<ItemId>, to: Move) {
        let mut engine = self.hub.engine();
        engine.queue.shift(ids, to);
        self.hub.change(&mut engine);
    }

    /// Answers the question about a name that is taken.
    pub fn answer(&self, id: ItemId, decision: Decision, for_all: bool) {
        let mut engine = self.hub.engine();
        engine.queue.answer(id, decision, for_all);
        self.hub.schedule(&mut engine);
        self.hub.change(&mut engine);
    }

    /// Every item of a list, for "select all".
    pub fn all(&self, tab: Tab) -> Vec<ItemId> {
        self.hub.engine().queue.all(tab)
    }

    /// The lines `from..from + count` of a list.
    pub fn rows(&self, tab: Tab, from: usize, count: usize) -> Vec<Row> {
        let engine = self.hub.engine();
        let queue = &engine.queue;
        let part = queue.part(tab, from, count.min(500));
        part.into_iter()
            .map(|(item, state)| Row {
                id: item.id,
                direction: item.direction,
                name: item.name.clone(),
                from: item.from.clone(),
                to: item.to.clone(),
                server: queue
                    .servers
                    .get(&item.server)
                    .map(label)
                    .unwrap_or_default(),
                folder: item.folder,
                size: item.size,
                state,
                error: item
                    .failure
                    .as_ref()
                    .map(|f| FileError::new(f.kind, &f.detail)),
                done: item.started.as_ref().map_or(0, |started| started.written),
            })
            .collect()
    }

    /// Files that are being copied right now.
    pub fn running(&self) -> usize {
        self.hub.engine().running.len()
    }

    /// Follows changes of the saved sessions.
    pub fn sync_sessions(&self, sessions: &[Session]) {
        self.hub.engine().queue.sync_sessions(sessions);
    }

    /// The window starts anew and knows nothing of a question it was asked.
    /// The user can start again what waited for the answer.
    pub fn window_is_new(&self) {
        let servers: Vec<u32> = self.hub.engine().servers.keys().copied().collect();
        for server in servers {
            let request = FIRST_REQUEST + RequestId::from(server);
            self.hub.shared.forget_questions(request);
        }
    }

    pub fn summary(&self) -> Summary {
        self.hub.summary()
    }

    /// Ends the transfers and writes the queue. Blocks for a moment.
    pub fn finish(&self) {
        self.hub.ended.store(true, Ordering::Relaxed);
        self.hub.engine().dirty = true;
        self.hub.save_now();
    }
}

impl Drop for Transfers {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}
