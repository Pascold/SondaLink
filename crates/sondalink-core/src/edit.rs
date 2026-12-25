//! Files of servers that are open in a program of this computer. Each one
//! is copied into a folder of its own. When the program saves the copy, the
//! window offers to send it back. Nothing on the server is overwritten that
//! changed there in the meantime, unless the user says so.
//!
//! Copies with changes that were not sent stay on the disk, also when
//! SondaLink ends, and are listed the next time.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use crate::files::local::LocalFs;
use crate::files::name::from_os;
use crate::files::{FileError, FileErrorKind, Kind, Meta, RemoteFs};
use crate::private;
use crate::session::{new_id, Session};
use crate::transfer::copy::{clean_up, target_name, Limiter, Progress, Work};
use crate::transfer::{Decision, Direction};

pub type EditId = u64;

/// How often the copies are looked at. A file counts as saved once it
/// stays the same from one look to the next.
const TICK: Duration = Duration::from_secs(1);
/// Files up to this size are compared by what is in them, larger ones by
/// size and date.
const SMALL: u64 = 4 * 1024 * 1024;

const MANIFEST: &str = "edit.json";
const LOCK: &str = "lock";
/// The program may make files of its own beside the copy.
const FILES: &str = "files";

/// Endings of documents and pictures, which open in the program the system
/// has for them. Everything else opens in a text editor: many endings make
/// the system run a file instead of showing it, and the server chose them.
const DOCUMENTS: &[&str] = &[
    "bmp", "docx", "gif", "ico", "jpeg", "jpg", "odg", "odp", "ods", "odt", "pdf", "png", "pptx",
    "psd", "rtf", "tif", "tiff", "webp", "xcf", "xlsx",
];

/// Whether a file with this name opens in the program for its ending, and
/// not in a text editor.
pub fn is_document(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ending)| {
        DOCUMENTS
            .iter()
            .any(|known| ending.eq_ignore_ascii_case(known))
    })
}

/// How the file on the server is not the one the copy was made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Clash {
    Changed,
    Gone,
    /// The server does not tell enough to know.
    Unsure,
}

/// What to do about a [`Clash`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    Overwrite,
    /// Sends the copy under a new name beside the file.
    Beside,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum State {
    /// On its way here.
    Opening,
    /// It did not get here.
    NotOpened {
        error: FileError,
    },
    /// The same here and there, as far as is known.
    Open,
    /// Saved here, and not sent.
    Changed,
    Sending,
    /// Saved here, and waits for a [`Choice`].
    Clash {
        clash: Clash,
    },
    NotSent {
        error: FileError,
    },
    /// From an earlier run, with changes that were not sent.
    Kept,
}

impl State {
    /// The copy has something the server does not have.
    fn is_unsent(&self) -> bool {
        !matches!(self, Self::Opening | Self::NotOpened { .. } | Self::Open)
    }

    fn is_watched(&self) -> bool {
        matches!(
            self,
            Self::Open | Self::Changed | Self::Clash { .. } | Self::NotSent { .. }
        )
    }
}

/// An open file as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Edited {
    pub id: EditId,
    pub name: String,
    /// Its folder on the server.
    pub folder: String,
    pub server: String,
    #[serde(flatten)]
    pub state: State,
    /// Goes up with every time the copy was saved.
    pub change: u32,
    /// Changes are sent without a question.
    pub always: bool,
    pub done: u64,
    pub size: Option<u64>,
    /// Why no program shows it.
    pub not_shown: Option<String>,
}

/// A copy as it was at some time. Programs may save twice in a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    size: u64,
    /// Nanoseconds since 1970.
    modified: u64,
}

/// The file of the server that the copy belongs to.
#[derive(Debug, Clone, Copy, Default)]
struct Version {
    size: Option<u64>,
    modified: Option<i64>,
    /// Of small files, see [`Fingerprint`].
    content: Option<u64>,
}

/// Tells contents apart (FNV-1a). It notices changes; it is no protection
/// from someone who wants two files to look the same.
struct Fingerprint(u64);

impl Fingerprint {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// What is kept beside a copy, for the next start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Manifest {
    server: String,
    folder: String,
    name: String,
    /// The name of the copy.
    file: String,
    /// The copy as the server has it. Nothing until it is here.
    synced: Option<Stamp>,
}

/// The folder of one copy.
struct Home {
    dir: PathBuf,
    /// Keeps other SondaLinks away from it.
    lock: Option<File>,
}

impl Home {
    /// Blocks, as everything here.
    fn new(root: &Path) -> io::Result<Self> {
        let dir = root.join(new_id(&[]));
        private::create_dir_all(&dir.join(FILES))?;
        let lock = lock(&dir)?;
        Ok(Self {
            dir,
            lock: Some(lock),
        })
    }

    fn write(&self, manifest: &Manifest) -> io::Result<()> {
        private::write(&self.dir.join(MANIFEST), &serde_json::to_vec(manifest)?)
    }

    fn file(&self, manifest: &Manifest) -> PathBuf {
        self.dir
            .join(FILES)
            .join(crate::files::local::to_path(&manifest.file))
    }

    /// Removes the copy. A program may still hold it; then it goes at the
    /// next start, unless it was changed again.
    fn remove(mut self, manifest: &Manifest) {
        let synced = stamp(&self.file(manifest));
        let manifest = Manifest {
            synced,
            ..manifest.clone()
        };
        if let Err(error) = self.write(&manifest) {
            tracing::warn!("a copy is not marked: {error}");
        }
        self.lock = None;
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            tracing::info!("a copy stays until the next start: {error}");
        }
    }
}

fn lock(dir: &Path) -> io::Result<File> {
    let file = private::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(LOCK))?;
    file.try_lock().map_err(io::Error::from)?;
    Ok(file)
}

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let since = metadata.modified().ok()?.duration_since(UNIX_EPOCH);
    Some(Stamp {
        size: metadata.len(),
        modified: since.map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)),
    })
}

/// The fingerprint of a small file of this computer.
fn content(path: &Path) -> io::Result<Option<u64>> {
    let mut file = File::open(path)?;
    if file.metadata()?.len() > SMALL {
        return Ok(None);
    }
    let mut print = Fingerprint::new();
    let mut piece = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut piece)?;
        if read == 0 {
            return Ok(Some(print.0));
        }
        print.add(piece.get(..read).unwrap_or_default());
    }
}

/// Runs something that may wait for the disk.
async fn on_disk<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, FileError> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result.map_err(FileError::from),
        Err(error) => Err(FileError::new(FileErrorKind::Other, error)),
    }
}

/// Whether the file on the server is another than `base`.
async fn clash(fs: &dyn RemoteFs, path: &str, base: Version) -> Result<Option<Clash>, FileError> {
    let now = match fs.stat_target(path).await {
        Ok(now) => now,
        Err(error) if error.kind == FileErrorKind::NotFound => return Ok(Some(Clash::Gone)),
        Err(error) => return Err(error),
    };
    let sizes = now.size.zip(base.size);
    if now.kind != Kind::File || sizes.is_some_and(|(now, base)| now != base) {
        return Ok(Some(Clash::Changed));
    }
    if let Some(content) = base.content {
        let mut reader = fs.read(path, 0, now.size).await?;
        let mut print = Fingerprint::new();
        let mut read = 0;
        while let Some(piece) = reader.read().await? {
            read += piece.len() as u64;
            if read > SMALL {
                return Ok(Some(Clash::Changed));
            }
            print.add(&piece);
        }
        return Ok((print.0 != content).then_some(Clash::Changed));
    }
    Ok(match now.modified.zip(base.modified) {
        Some((now, base)) => (now != base).then_some(Clash::Changed),
        None => Some(Clash::Unsure),
    })
}

struct Edit {
    session: Session,
    /// On the server.
    path: String,
    manifest: Manifest,
    /// Nothing until its folder is made.
    home: Option<Home>,
    state: State,
    base: Version,
    /// The copy as it was at the last look.
    seen: Option<Stamp>,
    /// The copy as it was when the window was told about a change.
    told: Option<Stamp>,
    change: u32,
    always: bool,
    /// Sending broke off, so the file on the server may be half of this
    /// one. That is no change of someone else.
    torn: bool,
    progress: Arc<Progress>,
    size: Option<u64>,
    not_shown: Option<String>,
    work: Option<AbortHandle>,
}

impl Edit {
    fn file(&self) -> Option<PathBuf> {
        self.home.as_ref().map(|home| home.file(&self.manifest))
    }

    fn write_manifest(&self) {
        if let Some(Err(error)) = self.home.as_ref().map(|home| home.write(&self.manifest)) {
            tracing::warn!("the state of a copy is not saved: {error}");
        }
    }
}

/// Finds the open files of a server.
pub type FindFiles = Box<dyn Fn(&Session) -> Option<Arc<dyn RemoteFs>> + Send + Sync>;
/// Shows a file in a program; blocks. The error is for the user's details.
pub type Show = Box<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;
/// Takes the list whenever something in it changed.
pub type Tell = Box<dyn Fn(Vec<Edited>) + Send + Sync>;

struct Inner {
    /// Nothing without a data folder.
    root: Option<PathBuf>,
    find: FindFiles,
    show: Show,
    tell: Tell,
    /// The window hears about one state after the other.
    telling: Mutex<()>,
    edits: Mutex<Edits>,
    runtime: Handle,
}

#[derive(Default)]
struct Edits {
    last: EditId,
    all: Vec<(EditId, Edit)>,
}

impl Edits {
    fn get(&mut self, id: EditId) -> Option<&mut Edit> {
        let mut all = self.all.iter_mut();
        all.find(|(known, _)| *known == id).map(|(_, edit)| edit)
    }

    fn add(&mut self, edit: Edit) -> EditId {
        self.last += 1;
        self.all.push((self.last, edit));
        self.last
    }

    fn remove(&mut self, id: EditId) -> Option<Edit> {
        let at = self.all.iter().position(|(known, _)| *known == id)?;
        Some(self.all.remove(at).1)
    }
}

/// The files that are open in programs of this computer.
#[derive(Clone)]
pub struct Editing(Arc<Inner>);

impl Editing {
    /// Finds copies of earlier runs in `root`: those without changes are
    /// removed, the others listed.
    pub fn start(
        root: Option<PathBuf>,
        runtime: Handle,
        find: FindFiles,
        show: Show,
        tell: Tell,
    ) -> Self {
        let inner = Arc::new(Inner {
            root,
            find,
            show,
            tell,
            telling: Mutex::default(),
            edits: Mutex::default(),
            runtime: runtime.clone(),
        });
        let watching = Arc::downgrade(&inner);
        let looking = inner.clone();
        runtime.spawn_blocking(move || looking.find_kept());
        runtime.spawn(async move {
            loop {
                tokio::time::sleep(TICK).await;
                let Some(inner) = watching.upgrade() else {
                    return;
                };
                inner.look().await;
            }
        });
        Self(inner)
    }

    pub fn list(&self) -> Vec<Edited> {
        self.0.list()
    }

    /// Copies with something the server does not have.
    pub fn unsent(&self) -> usize {
        let edits = self.0.edits();
        let all = edits.all.iter();
        all.filter(|(_, edit)| edit.state.is_unsent() && edit.state != State::Kept)
            .count()
    }

    /// Opens the file `name` of `folder` on a server.
    pub fn open(
        &self,
        session: &Session,
        fs: Arc<dyn RemoteFs>,
        folder: &str,
        name: &str,
    ) -> Result<(), FileError> {
        let path = fs.join(folder, name)?;
        let manifest = Manifest {
            server: session.name.clone(),
            folder: folder.to_owned(),
            name: name.to_owned(),
            file: target_name(&LocalFs, name)?,
            synced: None,
        };
        let known = {
            let edits = self.0.edits();
            let mut all = edits.all.iter();
            all.find(|(_, edit)| {
                edit.state != State::Kept && edit.path == path && edit.session.same_login(session)
            })
            .map(|(id, _)| *id)
        };
        let inner = self.0.clone();
        let session = session.clone();
        self.0.runtime.spawn(async move {
            if let Some(known) = known {
                if inner.show_again(known, &*fs).await {
                    return;
                }
            }
            inner.open(session, fs, path, manifest).await;
        });
        Ok(())
    }

    /// Shows the copy in its program again.
    pub fn show(&self, id: EditId) {
        let inner = self.0.clone();
        self.0.runtime.spawn(async move { inner.show(id).await });
    }

    /// Where the copy is.
    pub fn file(&self, id: EditId) -> Option<PathBuf> {
        self.0.edits().get(id)?.file()
    }

    /// Sends the copy to the server. `always` does so from now on whenever
    /// it is saved.
    pub fn send(&self, id: EditId, choice: Option<Choice>, always: bool) {
        self.0.send(id, choice, Some(always));
    }

    /// Asks again before the copy is sent.
    pub fn ask_again(&self, id: EditId) {
        if let Some(edit) = self.0.edits().get(id) {
            edit.always = false;
        }
        self.0.tell();
    }

    /// Ends it and removes the copy. False if there are changes that were
    /// not sent and `discard` does not say that they may go.
    pub async fn close(&self, id: EditId, discard: bool) -> bool {
        let file = self.file(id);
        // The last look was up to a second ago.
        let now = tokio::task::spawn_blocking(move || file.and_then(|file| stamp(&file)));
        let now = now.await.ok().flatten();
        let edit = {
            let mut edits = self.0.edits();
            let Some(edit) = edits.get(id) else {
                return true;
            };
            if edit.state == State::Sending {
                return false;
            }
            let saved = edit.state == State::Open && now.is_some() && now != edit.manifest.synced;
            if !discard && (saved || edit.state.is_unsent()) {
                return false;
            }
            edits.remove(id)
        };
        if let Some(edit) = edit {
            if let Some(work) = edit.work {
                work.abort();
            }
            if let Some(home) = edit.home {
                let removing = move || home.remove(&edit.manifest);
                let _ = tokio::task::spawn_blocking(removing).await;
            }
        }
        self.0.tell();
        true
    }
}

impl Inner {
    fn edits(&self) -> MutexGuard<'_, Edits> {
        self.edits.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn list(&self) -> Vec<Edited> {
        let edits = self.edits();
        let all = edits.all.iter().map(|(id, edit)| Edited {
            id: *id,
            name: edit.manifest.name.clone(),
            folder: edit.manifest.folder.clone(),
            server: edit.manifest.server.clone(),
            state: edit.state.clone(),
            change: edit.change,
            always: edit.always,
            done: edit.progress.done.load(Ordering::Relaxed),
            size: edit.size,
            not_shown: edit.not_shown.clone(),
        });
        all.collect()
    }

    fn tell(&self) {
        let _one = self.telling.lock().unwrap_or_else(PoisonError::into_inner);
        (self.tell)(self.list());
    }

    /// Changes an edit that is still there, and tells the window.
    fn change<T>(&self, id: EditId, change: impl FnOnce(&mut Edit) -> T) -> Option<T> {
        let changed = self.edits().get(id).map(change);
        self.tell();
        changed
    }

    /// Blocks.
    fn find_kept(&self) {
        let Some(entries) = self.root.as_ref().and_then(|r| std::fs::read_dir(r).ok()) else {
            return;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            // A folder without a list of its own is not one of these.
            let Ok(text) = std::fs::read(dir.join(MANIFEST)) else {
                continue;
            };
            let Ok(manifest) = serde_json::from_slice::<Manifest>(&text) else {
                tracing::warn!("{} is not understood and stays", dir.display());
                continue;
            };
            // Another SondaLink may have it open.
            let Ok(lock) = lock(&dir) else {
                continue;
            };
            let home = Home {
                dir,
                lock: Some(lock),
            };
            let now = stamp(&home.file(&manifest));
            if manifest.synced.is_none() || now.is_none() || now == manifest.synced {
                home.remove(&manifest);
                continue;
            }
            self.edits().add(Edit {
                session: Session::default(),
                path: String::new(),
                size: now.map(|now| now.size),
                manifest,
                home: Some(home),
                state: State::Kept,
                base: Version::default(),
                seen: now,
                told: now,
                change: 0,
                always: false,
                torn: false,
                progress: Arc::default(),
                not_shown: None,
                work: None,
            });
        }
        self.tell();
    }

    async fn show(&self, id: EditId) {
        let Some(file) = self.edits().get(id).and_then(|edit| edit.file()) else {
            return;
        };
        let shown = tokio::task::block_in_place(|| (self.show)(&file));
        if let Err(error) = &shown {
            tracing::warn!("no program shows the file: {error}");
        }
        self.change(id, |edit| edit.not_shown = shown.err());
    }

    /// Shows a file that is open already. False if it has to be fetched:
    /// the server has another one by now, and no change here is lost.
    async fn show_again(&self, id: EditId, fs: &dyn RemoteFs) -> bool {
        let known = self.edits().get(id).map(|edit| {
            let synced = edit.manifest.synced;
            let (path, file) = (edit.path.clone(), edit.file());
            (edit.state.clone(), path, file, synced, edit.base)
        });
        let Some((state, path, file, synced, base)) = known else {
            return false;
        };
        let current = match state {
            State::Opening | State::Sending => return true,
            State::NotOpened { .. } => false,
            State::Open => {
                let now = file.as_deref().and_then(stamp);
                let same = async { matches!(clash(fs, &path, base).await, Ok(None)) };
                (now.is_some() && now != synced) || same.await
            }
            _ => true,
        };
        if current {
            self.show(id).await;
            return true;
        }
        let old = self.edits().remove(id);
        if let Some(Edit {
            manifest,
            home: Some(home),
            ..
        }) = old
        {
            let _ = tokio::task::spawn_blocking(move || home.remove(&manifest)).await;
        }
        false
    }

    async fn open(
        self: Arc<Self>,
        session: Session,
        fs: Arc<dyn RemoteFs>,
        path: String,
        manifest: Manifest,
    ) {
        let progress = Arc::new(Progress::default());
        let id = self.edits().add(Edit {
            session,
            path: path.clone(),
            manifest: manifest.clone(),
            home: None,
            state: State::Opening,
            base: Version::default(),
            seen: None,
            told: None,
            change: 0,
            always: false,
            torn: false,
            progress: progress.clone(),
            size: None,
            not_shown: None,
            work: None,
        });
        self.tell();
        let inner = self.clone();
        let work = self.runtime.spawn(async move {
            match inner.fetch(id, &*fs, &path, manifest, &progress).await {
                Ok((base, synced)) => {
                    inner.change(id, |edit| {
                        edit.base = base;
                        edit.manifest.synced = synced;
                        edit.seen = synced;
                        edit.told = synced;
                        edit.state = State::Open;
                        edit.write_manifest();
                    });
                    inner.show(id).await;
                }
                Err(error) => {
                    inner.change(id, |edit| edit.state = State::NotOpened { error });
                }
            }
        });
        if let Some(edit) = self.edits().get(id) {
            edit.work = Some(work.abort_handle());
        }
    }

    async fn fetch(
        &self,
        id: EditId,
        fs: &dyn RemoteFs,
        path: &str,
        manifest: Manifest,
        progress: &Progress,
    ) -> Result<(Version, Option<Stamp>), FileError> {
        let root = self.root.clone();
        let root = root.ok_or_else(|| FileError::new(FileErrorKind::Unsupported, "no folder"))?;
        // Before it is copied: should it change right after, that is found
        // when the copy is sent.
        let there: Meta = fs.stat_target(path).await?;
        let (name, first) = (manifest.name.clone(), manifest.clone());
        let home = on_disk(move || {
            let home = Home::new(&root)?;
            home.write(&first)?;
            Ok(home)
        })
        .await?;
        let file = home.file(&manifest);
        let folder = from_os(home.dir.join(FILES).as_os_str());
        self.change(id, |edit| {
            edit.home = Some(home);
            edit.size = there.size;
        })
        .ok_or_else(FileError::closed)?;
        let work = Work {
            direction: Direction::Download,
            from: fs,
            to: &LocalFs,
            source: path.to_owned(),
            folder: &folder,
            name: &name,
            known: None,
            decision: Some(Decision::Overwrite),
            started: None,
            again: false,
            progress,
            limiter: &Limiter::default(),
        };
        work.copy().await?;
        let (content, synced) = on_disk(move || Ok((content(&file)?, stamp(&file)))).await?;
        let base = Version {
            size: there.size,
            modified: there.modified,
            content,
        };
        Ok((base, synced))
    }

    /// Looks which copies were saved.
    async fn look(self: &Arc<Self>) {
        let watched: Vec<(EditId, PathBuf)> = {
            let edits = self.edits();
            let all = edits.all.iter().filter(|(_, e)| e.state.is_watched());
            all.filter_map(|(id, edit)| Some((*id, edit.file()?)))
                .collect()
        };
        let looks = tokio::task::spawn_blocking(move || {
            let looks = watched.into_iter();
            looks
                .map(|(id, file)| (id, stamp(&file), file))
                .collect::<Vec<_>>()
        });
        for (id, now, file) in looks.await.unwrap_or_default() {
            let saved = self.edits().get(id).and_then(|edit| {
                let calm = now.is_some() && now == edit.seen;
                edit.seen = now;
                let new = now != edit.told && now != edit.manifest.synced;
                (calm && new && edit.state.is_watched()).then_some(edit.base)
            });
            let (Some(base), Some(now)) = (saved, now) else {
                continue;
            };
            let print = on_disk(move || content(&file)).await.ok().flatten();
            let auto = self.change(id, |edit| {
                edit.told = Some(now);
                if print.is_some() && print == base.content && !edit.torn {
                    // Saved, but the same.
                    edit.manifest.synced = Some(now);
                    edit.state = State::Open;
                    edit.write_manifest();
                    return false;
                }
                edit.change += 1;
                edit.state = State::Changed;
                // An empty file is more often an accident than wanted.
                edit.always && (now.size > 0 || base.size == Some(0))
            });
            if auto == Some(true) {
                self.send(id, None, None);
            }
        }
        let busy = {
            let edits = self.edits();
            let mut all = edits.all.iter();
            all.any(|(_, e)| matches!(e.state, State::Opening | State::Sending))
        };
        if busy {
            self.tell();
        }
    }

    fn send(self: &Arc<Self>, id: EditId, choice: Option<Choice>, always: Option<bool>) {
        let ready = self.change(id, |edit| {
            if !edit.state.is_watched() {
                return false;
            }
            edit.always = always.unwrap_or(edit.always);
            edit.progress = Arc::default();
            edit.state = State::Sending;
            true
        });
        if ready != Some(true) {
            return;
        }
        let inner = self.clone();
        self.runtime.spawn(async move {
            let state = match inner.send_now(id, choice).await {
                Ok(None) => State::Open,
                Ok(Some(clash)) => State::Clash { clash },
                Err(error) => State::NotSent { error },
            };
            inner.change(id, |edit| edit.state = state);
        });
    }

    async fn send_now(
        &self,
        id: EditId,
        choice: Option<Choice>,
    ) -> Result<Option<Clash>, FileError> {
        let known = self.edits().get(id).and_then(|edit| {
            let (path, manifest) = (edit.path.clone(), edit.manifest.clone());
            let progress = edit.progress.clone();
            let file = edit.file()?;
            let session = edit.session.clone();
            Some((
                session, path, manifest, progress, file, edit.base, edit.torn,
            ))
        });
        let (session, path, manifest, progress, file, base, torn) =
            known.ok_or_else(FileError::closed)?;
        let fs = (self.find)(&session).ok_or_else(FileError::closed)?;
        let fs = &*fs;
        let source = from_os(file.as_os_str());
        let (print, now) = on_disk(move || Ok((content(&file)?, stamp(&file)))).await?;
        if let Some(edit) = self.edits().get(id) {
            edit.size = now.map(|now| now.size);
            edit.told = now;
        }
        if choice.is_none() && !torn {
            if let Some(clash) = clash(fs, &path, base).await? {
                return Ok(Some(clash));
            }
        }
        let beside = choice == Some(Choice::Beside);
        let work = Work {
            direction: Direction::Upload,
            from: &LocalFs,
            to: fs,
            source,
            folder: &manifest.folder,
            name: &manifest.name,
            known: None,
            decision: Some(match beside {
                true => Decision::KeepBoth,
                false => Decision::Overwrite,
            }),
            started: None,
            again: false,
            progress: &progress,
            limiter: &Limiter::default(),
        };
        let sent = work.copy().await;
        let started = progress.started();
        if let Err(error) = sent {
            match started {
                Some(started) if beside => clean_up(fs, &started).await,
                Some(_) => {
                    self.change(id, |edit| edit.torn = true);
                }
                None => {}
            }
            return Err(error);
        }
        let path = started.filter(|_| beside).map_or(path, |s| s.target);
        let there = fs.stat_target(&path).await.ok();
        self.change(id, |edit| {
            edit.base = Version {
                size: there.map_or(now.map(|now| now.size), |there| there.size),
                modified: there.and_then(|there| there.modified),
                content: print,
            };
            // The new name is what follows the folder.
            let inside = path.strip_prefix(&manifest.folder).filter(|_| beside);
            if let Some(name) = inside {
                let slash = |c| matches!(c, '/' | '\\');
                let name = name.strip_prefix(slash).unwrap_or(name);
                name.clone_into(&mut edit.manifest.name);
            }
            edit.path = path;
            edit.torn = false;
            edit.manifest.synced = now;
            edit.write_manifest();
        });
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;

    use super::*;

    struct Desk {
        dir: tempfile::TempDir,
        editing: Editing,
        lists: mpsc::Receiver<Vec<Edited>>,
        shown: mpsc::Receiver<PathBuf>,
        /// The connection to the server is there.
        connected: Arc<AtomicBool>,
        runtime: tokio::runtime::Runtime,
    }

    fn text(path: &Path) -> String {
        from_os(std::path::absolute(path).unwrap().as_os_str()).replace('\\', "/")
    }

    impl Desk {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir(dir.path().join("there")).unwrap();
            Self::on(dir)
        }

        /// The server is a folder of this computer.
        fn on(dir: tempfile::TempDir) -> Self {
            let mut runtime = tokio::runtime::Builder::new_multi_thread();
            let runtime = runtime.worker_threads(2).enable_all().build().unwrap();
            let (tell, lists) = mpsc::channel();
            let (show, shown) = mpsc::channel();
            let connected = Arc::new(AtomicBool::new(true));
            let there = connected.clone();
            let editing = Editing::start(
                Some(dir.path().join("edits")),
                runtime.handle().clone(),
                Box::new(move |_| {
                    let there = there.load(Ordering::SeqCst);
                    there.then(|| Arc::new(LocalFs) as Arc<dyn RemoteFs>)
                }),
                Box::new(move |file| show.send(file.to_owned()).map_err(|e| e.to_string())),
                Box::new(move |list| {
                    let _ = tell.send(list);
                }),
            );
            Self {
                dir,
                editing,
                lists,
                shown,
                connected,
                runtime,
            }
        }

        fn server(&self, name: &str) -> PathBuf {
            self.dir.path().join("there").join(name)
        }

        fn open(&self, name: &str) -> (EditId, PathBuf) {
            let folder = text(&self.dir.path().join("there"));
            let session = Session::default();
            self.editing
                .open(&session, Arc::new(LocalFs), &folder, name)
                .unwrap();
            let file = self.shown.recv_timeout(Duration::from_secs(10)).unwrap();
            let list = self
                .until(|e| self.editing.file(e.id).is_some_and(|f| f == file) && e.name == name);
            (list.id, file)
        }

        fn until(&self, what: impl Fn(&Edited) -> bool) -> Edited {
            loop {
                let list = self.lists.recv_timeout(Duration::from_secs(10));
                let list = list.unwrap_or_else(|_| panic!("{:?}", self.editing.list()));
                if let Some(found) = list.into_iter().find(&what) {
                    return found;
                }
            }
        }

        fn close(&self, id: EditId, discard: bool) -> bool {
            self.runtime.block_on(self.editing.close(id, discard))
        }

        fn copies(&self) -> usize {
            std::fs::read_dir(self.dir.path().join("edits")).map_or(0, Iterator::count)
        }
    }

    #[test]
    fn a_saved_file_is_sent_when_the_user_says_so() {
        let desk = Desk::new();
        let there = desk.server("a.conf");
        std::fs::write(&there, "one").unwrap();
        let (id, file) = desk.open("a.conf");
        assert_eq!(std::fs::read(&file).unwrap(), b"one");
        assert_eq!(file.file_name().unwrap(), "a.conf");

        std::fs::write(&file, "two!").unwrap();
        desk.until(|e| e.state == State::Changed && e.change == 1);
        assert_eq!(std::fs::read(&there).unwrap(), b"one");
        assert_eq!(desk.editing.unsent(), 1);
        assert!(!desk.close(id, false));

        desk.editing.send(id, None, true);
        desk.until(|e| e.state == State::Open);
        assert_eq!(std::fs::read(&there).unwrap(), b"two!");
        assert_eq!(desk.editing.unsent(), 0);

        // From now on by itself, but not an empty file.
        std::fs::write(&file, "three").unwrap();
        desk.until(|e| e.state == State::Sending);
        desk.until(|e| e.state == State::Open);
        assert_eq!(std::fs::read(&there).unwrap(), b"three");
        std::fs::write(&file, "").unwrap();
        desk.until(|e| e.state == State::Changed);
        std::thread::sleep(TICK * 2);
        assert_eq!(std::fs::read(&there).unwrap(), b"three");

        assert!(desk.close(id, true));
        assert_eq!(desk.copies(), 0);
    }

    #[test]
    fn a_change_on_the_server_is_not_overwritten() {
        let desk = Desk::new();
        let there = desk.server("a.txt");
        std::fs::write(&there, "one").unwrap();
        let (id, file) = desk.open("a.txt");
        let date = std::fs::metadata(&there).unwrap().modified().unwrap();
        // The same size and date: only the content tells.
        std::fs::write(&there, "ONE").unwrap();
        let open = File::options().write(true).open(&there).unwrap();
        open.set_modified(date).unwrap();
        drop(open);
        std::fs::write(&file, "mine").unwrap();
        desk.until(|e| e.state == State::Changed);
        desk.editing.send(id, None, false);
        let clash = Clash::Changed;
        desk.until(|e| e.state == State::Clash { clash });
        assert_eq!(std::fs::read(&there).unwrap(), b"ONE");

        // Beside it, and from then on that file is the one that is open.
        desk.editing.send(id, Some(Choice::Beside), false);
        let now = desk.until(|e| e.state == State::Open);
        assert_eq!(now.name, "a (2).txt");
        assert_eq!(std::fs::read(&there).unwrap(), b"ONE");
        assert_eq!(std::fs::read(desk.server("a (2).txt")).unwrap(), b"mine");

        std::fs::remove_file(desk.server("a (2).txt")).unwrap();
        std::fs::write(&file, "mine again").unwrap();
        desk.until(|e| e.state == State::Changed);
        desk.editing.send(id, None, false);
        let clash = Clash::Gone;
        desk.until(|e| e.state == State::Clash { clash });
        desk.editing.send(id, Some(Choice::Overwrite), false);
        desk.until(|e| e.state == State::Open);
        let sent = std::fs::read(desk.server("a (2).txt")).unwrap();
        assert_eq!(sent, b"mine again");
    }

    #[test]
    fn a_lost_connection_keeps_the_change() {
        let desk = Desk::new();
        std::fs::write(desk.server("a"), "one").unwrap();
        let (id, file) = desk.open("a");
        std::fs::write(&file, "two").unwrap();
        desk.until(|e| e.state == State::Changed);
        desk.connected.store(false, Ordering::SeqCst);
        desk.editing.send(id, None, false);
        let failed = desk.until(|e| matches!(e.state, State::NotSent { .. }));
        let error = FileError::closed();
        assert_eq!(failed.state, State::NotSent { error });
        desk.connected.store(true, Ordering::SeqCst);
        desk.editing.send(id, None, false);
        desk.until(|e| e.state == State::Open);
        assert_eq!(std::fs::read(desk.server("a")).unwrap(), b"two");
    }

    #[test]
    fn unsent_changes_are_there_the_next_time() {
        let mut desk = Desk::new();
        for name in ["same", "changed"] {
            std::fs::write(desk.server(name), "one").unwrap();
        }
        desk.open("same");
        let (_, file) = desk.open("changed");
        std::fs::write(&file, "precious").unwrap();
        desk.until(|e| e.state == State::Changed);
        let dir = std::mem::replace(&mut desk.dir, tempfile::tempdir().unwrap());
        // As after a crash.
        drop(desk);
        let desk = Desk::on(dir);
        let kept = desk.until(|_| true);
        assert_eq!((kept.name.as_str(), &kept.state), ("changed", &State::Kept));
        assert_eq!(desk.copies(), 1);
        let file = desk.editing.file(kept.id).unwrap();
        assert_eq!(std::fs::read(file).unwrap(), b"precious");
        assert!(!desk.close(kept.id, false));
        assert!(desk.close(kept.id, true));
        assert_eq!(desk.copies(), 0);
    }

    #[test]
    fn a_file_is_opened_once() {
        let desk = Desk::new();
        std::fs::write(desk.server("a"), "one").unwrap();
        let (id, file) = desk.open("a");
        assert_eq!(desk.open("a"), (id, file.clone()));
        // The server has a newer one, and there is nothing to lose here.
        std::fs::write(desk.server("a"), "newer").unwrap();
        let (newer, other) = desk.open("a");
        assert_ne!(newer, id);
        assert_eq!(std::fs::read(&other).unwrap(), b"newer");
        assert!(!file.exists());
        // Here there is, and it stays open.
        std::fs::write(&other, "mine").unwrap();
        desk.until(|e| e.state == State::Changed);
        std::fs::write(desk.server("a"), "newest").unwrap();
        let folder = text(&desk.dir.path().join("there"));
        let session = Session::default();
        let fs = Arc::new(LocalFs);
        desk.editing.open(&session, fs, &folder, "a").unwrap();
        let shown = desk.shown.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(shown, other);
        assert_eq!(std::fs::read(&other).unwrap(), b"mine");
    }

    #[test]
    fn what_cannot_be_opened_is_said() {
        let desk = Desk::new();
        std::fs::create_dir(desk.server("folder")).unwrap();
        let folder = text(&desk.dir.path().join("there"));
        for name in ["gone", "folder"] {
            let session = Session::default();
            let fs = Arc::new(LocalFs);
            desk.editing.open(&session, fs, &folder, name).unwrap();
            let failed = desk.until(|e| matches!(e.state, State::NotOpened { .. }));
            assert_eq!(failed.name, name);
            assert!(desk.close(failed.id, false));
        }
        let bad = desk.editing.open(
            &Session::default(),
            Arc::new(LocalFs),
            &folder,
            "../../escape",
        );
        assert_eq!(bad.unwrap_err().kind, FileErrorKind::Name);
        assert_eq!(desk.copies(), 0);
    }

    #[test]
    fn programs_of_the_server_are_shown_as_text() {
        for name in ["a.png", "Report.DOCX", "x.tar.pdf"] {
            assert!(is_document(name), "{name}");
        }
        for name in [
            "a.exe",
            "a.bat",
            "a.js",
            "a.lnk",
            "a.html",
            "a.svg",
            "a.docm",
            "a.py",
            "png",
            "a",
            "a.png.sh",
            "a.command",
            "a.desktop",
            ".pdf.exe",
        ] {
            assert!(!is_document(name), "{name}");
        }
    }
}
