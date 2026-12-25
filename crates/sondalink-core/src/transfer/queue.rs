//! The queue of transfers: what waits, what runs and what came of it. It
//! knows nothing about connections, and nothing here waits.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::copy::{Conflict, Started};
use crate::files::{FileError, FileErrorKind};
use crate::session::Session;

pub type ItemId = u64;

/// With this many files known, folders are only looked into when their
/// turn comes, so that a huge tree does not fill the memory.
const ENOUGH_FILES: usize = 10_000;
/// The most finished files kept in the list.
const MOST_DONE: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Upload,
    Download,
}

/// What happens to a file whose name is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    Overwrite,
    /// Only if the source is newer.
    IfNewer,
    /// Only if the sizes differ.
    IfSizeDiffers,
    /// What is there is the beginning, and the rest is added.
    Resume,
    /// Another name is found for the new one.
    KeepBoth,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Waiting,
    /// Waits until the user lets it go on.
    Held,
    Running,
    /// Waits for an answer.
    Asking,
    Failed,
    Done,
    /// Done without copying: it is there, or the user did not want it.
    Skipped,
}

/// A file or a folder to copy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    pub server: u32,
    /// Everything started together, for "do this for all".
    pub batch: u32,
    pub direction: Direction,
    /// The folder it is in.
    pub from: Arc<str>,
    /// The folder it goes to.
    pub to: Arc<str>,
    pub name: String,
    pub folder: bool,
    pub size: Option<u64>,
    pub modified: Option<i64>,
    /// Chosen by the user, and not found in a folder.
    pub top: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    /// It was started before, and this is how far it got.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<Started>,
    /// It may have been copied already, by a SondaLink that ended before it
    /// could write that down.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    #[serde(skip)]
    pub conflict: Option<Conflict>,
    #[serde(skip)]
    pub skipped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub kind: FileErrorKind,
    pub detail: String,
}

impl From<FileError> for Failure {
    fn from(error: FileError) -> Self {
        Self {
            kind: error.kind,
            detail: error.detail,
        }
    }
}

/// A list of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tab {
    Queued,
    Failed,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Move {
    First,
    Up,
    Down,
    Last,
}

/// Whether an item can start now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Now {
    Yes,
    /// Others have to end first.
    No,
    /// Its server is out of reach; another one may do.
    NotThisServer,
}

/// Everything that is saved.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Saved {
    version: u32,
    servers: Vec<(u32, Session)>,
    /// What the user decided for whole batches.
    rules: Vec<(u32, Decision)>,
    items: Vec<Item>,
}

const VERSION: u32 = 1;

impl Saved {
    /// Writes down how far running items are.
    pub fn set_started(&mut self, started: impl Fn(ItemId) -> Option<Started>) {
        for item in &mut self.items {
            if let Some(started) = started(item.id) {
                item.started = Some(started);
            }
        }
    }
}

/// How much there is and how much of it is done, since the queue was empty
/// the last time.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub files: u64,
    pub files_done: u64,
    pub bytes: u64,
    pub bytes_done: u64,
}

#[derive(Default)]
pub struct Queue {
    items: HashMap<ItemId, Item>,
    /// Waiting folders and files, in their order.
    folders: VecDeque<ItemId>,
    files: VecDeque<ItemId>,
    running: Vec<ItemId>,
    asking: VecDeque<ItemId>,
    failed: VecDeque<ItemId>,
    done: VecDeque<ItemId>,
    pub servers: HashMap<u32, Session>,
    rules: HashMap<u32, Decision>,
    /// Targets written since the queue was empty the last time, and of what.
    /// Two files whose names differ in case only are one on some systems.
    written: HashMap<u64, u64>,
    totals: Totals,
    /// Waiting files that have a beginning already.
    begun: HashSet<ItemId>,
    next: u64,
    /// Grows with every change.
    pub version: u64,
}

fn hash(text: impl std::hash::Hash) -> u64 {
    use std::hash::{DefaultHasher, Hasher as _};
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl Queue {
    fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.items.get(&id)
    }

    pub fn item_mut(&mut self, id: ItemId) -> Option<&mut Item> {
        self.version += 1;
        self.items.get_mut(&id)
    }

    pub fn running(&self) -> &[ItemId] {
        &self.running
    }

    pub fn rule(&self, batch: u32) -> Option<Decision> {
        self.rules.get(&batch).copied()
    }

    /// The number of the server, a new one if it is not known yet.
    pub fn server(&mut self, session: &Session) -> u32 {
        let known = |known: &Session| {
            known.id == session.id
                && (&known.host, known.port, &known.user)
                    == (&session.host, session.port, &session.user)
                && (known.auth, &known.key_file, &known.jump)
                    == (session.auth, &session.key_file, &session.jump)
        };
        if let Some((&key, saved)) = self.servers.iter_mut().find(|(_, s)| known(s)) {
            *saved = session.clone();
            return key;
        }
        let key = self.servers.keys().max().map_or(1, |most| most + 1);
        let session = Session {
            bookmarks: Vec::new(),
            ..session.clone()
        };
        self.servers.insert(key, session);
        key
    }

    pub fn new_batch(&mut self) -> u32 {
        u32::try_from(self.next_id()).unwrap_or(u32::MAX)
    }

    /// Nothing waits or runs.
    pub fn is_idle(&self) -> bool {
        self.folders.is_empty()
            && self.files.is_empty()
            && self.running.is_empty()
            && self.asking.is_empty()
    }

    /// Adds an item at the end and gives it its id.
    pub fn add(&mut self, mut item: Item) -> ItemId {
        if self.is_idle() {
            self.totals = Totals::default();
            self.written.clear();
        }
        let id = self.next_id();
        item.id = id;
        self.items.insert(id, item);
        self.count(id, true);
        self.wait(id, false);
        id
    }

    /// Adds an item that cannot be copied.
    pub fn add_failed(&mut self, mut item: Item, error: FileError) {
        let id = self.next_id();
        item.id = id;
        item.failure = Some(error.into());
        self.items.insert(id, item);
        self.failed.push_back(id);
        self.version += 1;
    }

    /// Counts the item in the totals, or not any more.
    fn count(&mut self, id: ItemId, add: bool) {
        let Some(item) = self.items.get(&id).filter(|item| !item.folder) else {
            return;
        };
        let size = item.size.unwrap_or_default();
        let totals = &mut self.totals;
        if add {
            totals.files += 1;
            totals.bytes += size;
        } else {
            totals.files = totals.files.saturating_sub(1);
            totals.bytes = totals.bytes.saturating_sub(size);
        }
    }

    /// The size of a file turned out to be another one.
    pub fn set_size(&mut self, id: ItemId, size: Option<u64>) {
        if self.items.get(&id).is_none_or(|item| item.size == size) {
            return;
        }
        self.count(id, false);
        if let Some(item) = self.items.get_mut(&id) {
            item.size = size;
        }
        self.count(id, true);
    }

    /// What the user chose turned out to be a folder.
    pub fn set_folder(&mut self, id: ItemId) {
        self.count(id, false);
        if let Some(item) = self.items.get_mut(&id) {
            item.folder = true;
        }
    }

    fn wait(&mut self, id: ItemId, first: bool) {
        let Some(item) = self.items.get(&id) else {
            return;
        };
        if item.started.is_some() {
            self.begun.insert(id);
        }
        let list = if item.folder {
            &mut self.folders
        } else {
            &mut self.files
        };
        if first {
            list.push_front(id);
        } else {
            list.push_back(id);
        }
        self.version += 1;
    }

    /// Takes the next item to run. `now` tells whether an item can start.
    pub fn take(&mut self, mut now: impl FnMut(&Item) -> Now) -> Option<ItemId> {
        let mut find = |list: &VecDeque<ItemId>| -> Option<usize> {
            let mut away = HashSet::new();
            for (index, id) in list.iter().enumerate() {
                let Some(item) = self.items.get(id) else {
                    continue;
                };
                if item.held || away.contains(&item.server) {
                    continue;
                }
                match now(item) {
                    Now::Yes => return Some(index),
                    Now::No => return None,
                    Now::NotThisServer => {
                        away.insert(item.server);
                    }
                }
            }
            None
        };
        // Folders first: the sooner their files are known, the sooner it is
        // known how long everything takes.
        let folder = match self.files.len() < ENOUGH_FILES {
            true => find(&self.folders),
            false => None,
        };
        let id = match folder {
            Some(index) => self.folders.remove(index),
            None => {
                let index = find(&self.files)?;
                self.files.remove(index)
            }
        }?;
        self.begun.remove(&id);
        self.running.push(id);
        self.version += 1;
        Some(id)
    }

    /// Takes an item out of the list it is in.
    fn unlist(&mut self, id: ItemId) {
        self.running.retain(|other| *other != id);
        for list in [
            &mut self.asking,
            &mut self.folders,
            &mut self.files,
            &mut self.failed,
            &mut self.done,
        ] {
            if let Some(index) = list.iter().position(|other| *other == id) {
                list.remove(index);
                break;
            }
        }
        self.version += 1;
    }

    /// Puts an item that ran back, in front of the others.
    pub fn put_back(&mut self, id: ItemId) {
        self.unlist(id);
        self.wait(id, true);
    }

    pub fn ask(&mut self, id: ItemId, conflict: Conflict) {
        self.unlist(id);
        if let Some(item) = self.items.get_mut(&id) {
            item.conflict = Some(conflict);
            self.asking.push_back(id);
        }
    }

    pub fn fail(&mut self, id: ItemId, error: FileError) {
        self.unlist(id);
        self.count(id, false);
        if let Some(item) = self.items.get_mut(&id) {
            item.failure = Some(error.into());
            self.failed.push_back(id);
        }
    }

    pub fn finish(&mut self, id: ItemId, skipped: bool) {
        self.unlist(id);
        let Some(item) = self.items.get_mut(&id) else {
            return;
        };
        item.skipped = skipped;
        item.started = None;
        if item.folder {
            // Only its files are worth a line.
            self.items.remove(&id);
        } else {
            self.totals.files_done += 1;
            self.totals.bytes_done += item.size.unwrap_or_default();
            self.done.push_back(id);
        }
        while self.done.len() > MOST_DONE {
            if let Some(old) = self.done.pop_front() {
                self.items.remove(&old);
            }
        }
        if self.is_idle() {
            self.forget_servers();
        }
    }

    /// Drops servers and rules nothing needs any more.
    fn forget_servers(&mut self) {
        let (servers, batches): (HashSet<u32>, HashSet<u32>) = self
            .items
            .values()
            .map(|item| (item.server, item.batch))
            .unzip();
        self.servers.retain(|key, _| servers.contains(key));
        self.rules.retain(|key, _| batches.contains(key));
    }

    /// Notes that `source` is written to `target`. False if something else
    /// was written there a moment ago.
    pub fn claim(&mut self, target: &str, source: &str) -> bool {
        let source = hash(source);
        *self.written.entry(hash(target)).or_insert(source) == source
    }

    pub fn asking(&self) -> usize {
        self.asking.len()
    }

    /// The first question, and how many more wait in its batch.
    pub fn question(&self) -> Option<(&Item, &Conflict, usize)> {
        let item = self.items.get(self.asking.front()?)?;
        let batch = self.asking.iter().filter_map(|id| self.items.get(id));
        let more = batch.filter(|other| other.batch == item.batch).count() - 1;
        Some((item, item.conflict.as_ref()?, more))
    }

    /// Answers the question about `id`, or about everything started with it.
    pub fn answer(&mut self, id: ItemId, decision: Decision, for_all: bool) {
        let Some(batch) = self.items.get(&id).map(|item| item.batch) else {
            return;
        };
        let answered: Vec<ItemId> = self
            .asking
            .iter()
            .copied()
            .filter(|other| {
                *other == id
                    || for_all
                        && self
                            .items
                            .get(other)
                            .is_some_and(|item| item.batch == batch)
            })
            .collect();
        if for_all {
            self.rules.insert(batch, decision);
        }
        for id in answered.into_iter().rev() {
            if let Some(item) = self.items.get_mut(&id) {
                item.decision = Some(decision);
                item.conflict = None;
            }
            self.put_back(id);
        }
    }

    /// Everything in a list of the window.
    pub fn all(&self, tab: Tab) -> Vec<ItemId> {
        self.ids(tab).collect()
    }

    fn ids(&self, tab: Tab) -> Box<dyn Iterator<Item = ItemId> + '_> {
        match tab {
            Tab::Queued => Box::new(
                self.running
                    .iter()
                    .chain(&self.asking)
                    .chain(&self.folders)
                    .chain(&self.files)
                    .copied(),
            ),
            Tab::Failed => Box::new(self.failed.iter().copied()),
            // The last one is the most interesting.
            Tab::Done => Box::new(self.done.iter().rev().copied()),
        }
    }

    pub fn count_of(&self, tab: Tab) -> usize {
        match tab {
            Tab::Queued => {
                self.running.len() + self.asking.len() + self.folders.len() + self.files.len()
            }
            Tab::Failed => self.failed.len(),
            Tab::Done => self.done.len(),
        }
    }

    /// A part of a list, for the lines on the screen.
    pub fn part(&self, tab: Tab, from: usize, count: usize) -> Vec<(&Item, State)> {
        let state = |item: &Item| match tab {
            Tab::Failed => State::Failed,
            Tab::Done if item.skipped => State::Skipped,
            Tab::Done => State::Done,
            Tab::Queued if self.running.contains(&item.id) => State::Running,
            Tab::Queued if item.conflict.is_some() => State::Asking,
            Tab::Queued if item.held => State::Held,
            Tab::Queued => State::Waiting,
        };
        self.ids(tab)
            .skip(from)
            .take(count)
            .filter_map(|id| self.items.get(&id))
            .map(|item| (item, state(item)))
            .collect()
    }

    pub fn totals(&self) -> Totals {
        // Those that were cancelled are gone from the items.
        let begun = self.begun.iter().filter_map(|id| self.items.get(id));
        let written = begun.filter_map(|item| Some(item.started.as_ref()?.written));
        Totals {
            bytes_done: self.totals.bytes_done + written.sum::<u64>(),
            ..self.totals
        }
    }

    /// Takes items out for good, except for those that run.
    pub fn remove(&mut self, ids: &HashSet<ItemId>) {
        let gone: HashSet<ItemId> = ids
            .iter()
            .copied()
            .filter(|id| !self.running.contains(id))
            .collect();
        for list in [&mut self.asking, &mut self.folders, &mut self.files] {
            list.retain(|id| !gone.contains(id));
        }
        // Those that failed or are done are not counted any more.
        let ended: HashSet<ItemId> = self.failed.iter().chain(&self.done).copied().collect();
        self.failed.retain(|id| !gone.contains(id));
        self.done.retain(|id| !gone.contains(id));
        for id in gone {
            if !ended.contains(&id) {
                self.count(id, false);
            }
            self.items.remove(&id);
        }
        self.version += 1;
        self.forget_servers();
    }

    /// An item that ran is not wanted any more.
    pub fn drop_running(&mut self, id: ItemId) {
        self.unlist(id);
        self.count(id, false);
        self.items.remove(&id);
    }

    pub fn hold(&mut self, ids: &HashSet<ItemId>, held: bool) {
        for id in ids {
            if let Some(item) = self.items.get_mut(id) {
                item.held = held;
            }
        }
        self.version += 1;
    }

    /// Lets items that failed try again.
    pub fn retry(&mut self, ids: &HashSet<ItemId>) {
        let again: Vec<ItemId> = self
            .failed
            .iter()
            .copied()
            .filter(|id| ids.contains(id))
            .collect();
        if self.is_idle() && !again.is_empty() {
            self.totals = Totals::default();
            self.written.clear();
        }
        self.failed.retain(|id| !ids.contains(id));
        for id in again {
            if let Some(item) = self.items.get_mut(&id) {
                item.failure = None;
                item.held = false;
                item.again = true;
                // It may ask again: things may look different now.
                item.decision = None;
            }
            self.count(id, true);
            self.wait(id, false);
        }
    }

    /// Moves waiting items within their list.
    pub fn shift(&mut self, ids: &HashSet<ItemId>, to: Move) {
        for list in [&mut self.folders, &mut self.files] {
            let slice = list.make_contiguous();
            match to {
                // Both keep the order of the others.
                Move::First => slice.sort_by_key(|id| !ids.contains(id)),
                Move::Last => slice.sort_by_key(|id| ids.contains(id)),
                Move::Up => {
                    for index in 1..slice.len() {
                        let pair = (slice.get(index - 1), slice.get(index));
                        if let (Some(before), Some(this)) = pair {
                            if ids.contains(this) && !ids.contains(before) {
                                slice.swap(index - 1, index);
                            }
                        }
                    }
                }
                Move::Down => {
                    for index in (1..slice.len()).rev() {
                        let pair = (slice.get(index - 1), slice.get(index));
                        if let (Some(this), Some(after)) = pair {
                            if ids.contains(this) && !ids.contains(after) {
                                slice.swap(index - 1, index);
                            }
                        }
                    }
                }
            }
        }
        self.version += 1;
    }

    /// What has to survive the end of the program.
    pub fn save(&self) -> Saved {
        let ids = self.ids(Tab::Queued).chain(self.failed.iter().copied());
        let items: Vec<Item> = ids.filter_map(|id| self.items.get(&id)).cloned().collect();
        let used: HashSet<u32> = items.iter().map(|item| item.server).collect();
        let servers = self.servers.iter().filter(|(key, _)| used.contains(key));
        Saved {
            version: VERSION,
            servers: servers.map(|(key, s)| (*key, s.clone())).collect(),
            rules: self.rules.iter().map(|(key, rule)| (*key, *rule)).collect(),
            items,
        }
    }

    /// `None` if it was written by a newer version.
    pub fn load(saved: Saved) -> Option<Self> {
        if saved.version > VERSION {
            return None;
        }
        let mut queue = Self {
            servers: saved.servers.into_iter().collect(),
            rules: saved.rules.into_iter().collect(),
            ..Self::default()
        };
        // Batches share the numbers.
        let numbers = saved
            .items
            .iter()
            .map(|item| item.id.max(item.batch.into()));
        queue.next = numbers.max().unwrap_or_default();
        for mut item in saved.items {
            let id = item.id;
            if !queue.servers.contains_key(&item.server) || queue.items.contains_key(&id) {
                continue;
            }
            let failed = item.failure.is_some();
            item.again = true;
            queue.items.insert(id, item);
            if failed {
                queue.failed.push_back(id);
            } else {
                queue.count(id, true);
                queue.wait(id, false);
            }
        }
        Some(queue)
    }

    /// Follows changes of the saved sessions. A session that leads
    /// somewhere else now must not lend its password to the old server.
    pub fn sync_sessions(&mut self, sessions: &[Session]) {
        for server in self.servers.values_mut().filter(|s| !s.id.is_empty()) {
            let same = sessions.iter().find(|session| {
                session.id == server.id
                    && (&session.host, session.port, &session.user)
                        == (&server.host, server.port, &server.user)
            });
            match same {
                Some(session) => {
                    *server = Session {
                        bookmarks: Vec::new(),
                        ..session.clone()
                    };
                }
                None => {
                    server.id = String::new();
                    server.save_password = false;
                }
            }
        }
    }
}

/// An error that says nothing about the file, only about the connection.
pub fn is_lost(error: &FileError) -> bool {
    matches!(error.kind, FileErrorKind::Closed | FileErrorKind::TimedOut)
}
