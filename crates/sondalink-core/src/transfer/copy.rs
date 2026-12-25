//! Copies one file, or looks into one folder. Both sides are a
//! [`RemoteFs`], so it is the same for every protocol and direction.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use super::queue::{Decision, Direction};
use crate::files::{
    name, Entry, FileError, FileErrorKind, FileWriter, Kind, Meta, RemoteFs, Start,
};

/// The end of a file that is compared before the rest is added to it.
const TAIL: u64 = 64 * 1024;
/// Numbers tried to find a free name.
const MOST_NAMES: u32 = 10_000;

/// How far a file got, and what its source was then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Started {
    pub size: Option<u64>,
    pub modified: Option<i64>,
    /// The name it is written to.
    pub target: String,
    /// It gets another name at the end.
    pub part: bool,
    /// There was nothing before, so nothing is lost with it.
    pub created: bool,
    /// Bytes that arrived for sure.
    pub written: u64,
}

/// Two files want the same name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Conflict {
    pub source: Meta,
    pub target: Meta,
}

/// Seen by the window while the file is copied.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub started: Mutex<Option<Started>>,
}

impl Progress {
    /// Where the file could be continued.
    pub fn started(&self) -> Option<Started> {
        let started = self.started.lock().unwrap_or_else(PoisonError::into_inner);
        started.clone().map(|started| Started {
            written: self.done.load(Ordering::Relaxed),
            ..started
        })
    }

    fn start(&self, started: Started) {
        self.done.store(started.written, Ordering::Relaxed);
        *self.started.lock().unwrap_or_else(PoisonError::into_inner) = Some(started);
    }
}

/// Keeps the speed below a limit.
#[derive(Debug, Default)]
pub struct Limiter {
    /// Bytes a second, 0 for no limit.
    pub rate: AtomicU64,
    free: Mutex<Option<Instant>>,
}

impl Limiter {
    async fn take(&self, bytes: usize) {
        let rate = self.rate.load(Ordering::Relaxed);
        if rate == 0 {
            return;
        }
        let from = {
            let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
            let now = Instant::now();
            let from = free.map_or(now, |free| free.max(now));
            #[allow(clippy::cast_precision_loss)]
            let takes = Duration::from_secs_f64(bytes as f64 / rate as f64);
            *free = Some(from + takes);
            from
        };
        tokio::time::sleep_until(from).await;
    }
}

/// A file to copy.
pub struct Work<'a> {
    pub direction: Direction,
    pub from: &'a dyn RemoteFs,
    pub to: &'a dyn RemoteFs,
    /// The path of the source.
    pub source: String,
    /// The folder of the target.
    pub folder: &'a str,
    pub name: &'a str,
    /// What the list of its folder said about it.
    pub known: Option<Meta>,
    pub decision: Option<Decision>,
    pub started: Option<Started>,
    pub again: bool,
    pub progress: &'a Progress,
    pub limiter: &'a Limiter,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It is there, with this size.
    Done(u64),
    Skipped,
    Ask(Conflict),
}

/// The name a file gets on this side. A server may have names this
/// computer cannot have; the characters it does not take are replaced.
pub fn target_name(to: &dyn RemoteFs, name: &str) -> Result<String, FileError> {
    if !name::is_plain(name) {
        return Err(FileError::new(FileErrorKind::Name, name));
    }
    if to.allows(name) {
        return Ok(name.to_owned());
    }
    let changed = name::for_windows(name);
    if to.allows(&changed) {
        return Ok(changed);
    }
    Err(FileError::new(FileErrorKind::Name, name))
}

/// `None` if there is nothing.
async fn look(fs: &dyn RemoteFs, path: &str) -> Result<Option<Meta>, FileError> {
    match fs.stat(path).await {
        Ok(meta) => Ok(Some(meta)),
        Err(error) if error.kind == FileErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The file that is really written to: an upload goes through links of the
/// server, a download replaces the link.
async fn look_through(work: &Work<'_>, path: &str) -> Result<Option<Meta>, FileError> {
    let found = look(work.to, path).await?;
    match (found, work.direction) {
        (Some(meta), Direction::Upload) if meta.kind == Kind::Link => {
            Ok(Some(work.to.stat_target(path).await.unwrap_or(meta)))
        }
        _ => Ok(found),
    }
}

/// `file.txt` as `file (2).txt`.
fn numbered(name: &str, number: u32) -> String {
    match name.rfind('.') {
        Some(dot) if dot > 0 => {
            let (stem, extension) = name.split_at(dot);
            format!("{stem} ({number}){extension}")
        }
        _ => format!("{name} ({number})"),
    }
}

/// The name of the file a download is written to first.
fn part_name(name: &str, number: u32) -> String {
    // Most systems take 255 bytes or characters.
    let mut end = name.len().min(230);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    let short = name.get(..end).unwrap_or_default();
    match number {
        1 => format!("{short}.part"),
        number => format!("{short}.{number}.part"),
    }
}

fn same_source(started: &Started, source: &Meta) -> bool {
    started.size.is_some()
        && started.modified.is_some()
        && (started.size, started.modified) == (source.size, source.modified)
}

/// How a file is written.
#[derive(Clone)]
struct Plan {
    /// The name it has in the end.
    path: String,
    /// The name it is written to.
    target: String,
    start: Start,
    /// The user agreed to lose what has the name.
    replace: bool,
}

/// Runs `make` with 1, 2, 3 and so on until it finds nothing in the way.
async fn first_free<T, F>(mut make: impl FnMut(u32) -> F) -> Result<T, FileError>
where
    F: Future<Output = Result<T, FileError>>,
{
    let mut number = 1;
    loop {
        match make(number).await {
            Err(error) if error.kind == FileErrorKind::Exists && number < MOST_NAMES => {
                number += 1;
            }
            result => return result,
        }
    }
}

impl Work<'_> {
    /// Copies the file. It can be given up at any time: what was written
    /// stays, and [`Progress::started`] tells how to go on.
    pub async fn copy(self) -> Result<Outcome, FileError> {
        // The list may be old, but the file is looked at again in the end.
        let fresh = self.started.is_none() && !self.again && self.decision.is_none();
        let exact = fresh && self.from.lists_exactly();
        let source = match self.known.filter(|known| exact && known.kind == Kind::File) {
            Some(known) => known,
            None => self.from.stat_target(&self.source).await?,
        };
        match source.kind {
            Kind::File => {}
            Kind::Folder => return Err(FileError::new(FileErrorKind::FolderLink, &self.source)),
            _ => return Err(FileError::new(FileErrorKind::Special, &self.source)),
        }
        let name = target_name(self.to, self.name)?;
        let path = self.to.join(self.folder, &name)?;
        // Nothing is in the way most of the time. Then a new file on a
        // server is just created, which saves waiting for an answer.
        if self.direction == Direction::Upload && fresh {
            match self.to.write(&path, Start::New).await {
                Ok(writer) => {
                    let plan = Plan {
                        target: path.clone(),
                        path,
                        start: Start::New,
                        replace: true,
                    };
                    return self.run(source, plan, Some(writer)).await;
                }
                Err(error) if super::queue::is_lost(&error) => return Err(error),
                Err(error) => {
                    // Not every server says why.
                    if look(self.to, &path).await?.is_none() {
                        return Err(error);
                    }
                }
            }
        }
        let found = look_through(&self, &path).await?;
        if let Some(plan) = self.go_on(&source, &path, found).await? {
            let whole = Plan {
                start: Start::Over,
                ..plan.clone()
            };
            let continued = matches!(plan.start, Start::At(_));
            return match self.over(source, plan).await {
                // Some FTP servers only take or give whole files.
                Err(error) if continued && error.kind == FileErrorKind::Unsupported => {
                    self.over(source, whole).await
                }
                result => result,
            };
        }
        let mut plan = Plan {
            target: path.clone(),
            path,
            start: Start::New,
            replace: false,
        };
        let Some(target) = found else {
            return self.run(source, plan, None).await;
        };
        if target.kind == Kind::Folder {
            return Err(FileError::new(FileErrorKind::Exists, &plan.path));
        }
        let same_size = source.size.is_some() && source.size == target.size;
        let undecided = self.again && self.decision.is_none();
        if undecided && same_size && source.modified.is_some_and(|m| Some(m) == target.modified) {
            return Ok(Outcome::Done(source.size.unwrap_or_default()));
        }
        let Some(decision) = self.decision else {
            return Ok(Outcome::Ask(Conflict { source, target }));
        };
        let wanted = match decision {
            Decision::Overwrite => true,
            Decision::IfNewer => match (source.modified, target.modified) {
                (Some(source), Some(target)) => source > target,
                _ => true,
            },
            Decision::IfSizeDiffers => !same_size,
            Decision::Skip => false,
            Decision::KeepBoth => {
                let to = self.to;
                let (folder, name) = (self.folder, &name);
                plan.path = first_free(|number| async move {
                    let path = to.join(folder, &numbered(name, number + 1))?;
                    match look(to, &path).await? {
                        Some(_) => Err(FileError::new(FileErrorKind::Exists, path)),
                        None => Ok(path),
                    }
                })
                .await?;
                plan.target.clone_from(&plan.path);
                return self.run(source, plan, None).await;
            }
            Decision::Resume => {
                let there = target.size.unwrap_or_default();
                self.check_beginning(&plan.path, there, source.size).await?;
                if same_size {
                    return Ok(Outcome::Done(there));
                }
                plan.start = Start::At(there);
                plan.replace = true;
                return self.run(source, plan, None).await;
            }
        };
        if !wanted {
            return Ok(Outcome::Skipped);
        }
        plan.replace = true;
        plan.start = Start::Over;
        self.over(source, plan).await
    }

    /// Writes over a file. Some FTP servers, ProFTPD among them, keep the
    /// rest of a longer one. Such a file is removed and sent again.
    async fn over(&self, source: Meta, plan: Plan) -> Result<Outcome, FileError> {
        let again = Plan {
            start: Start::New,
            ..plan.clone()
        };
        let whole = plan.start == Start::Over && self.direction == Direction::Upload;
        let error = match self.run(source, plan, None).await {
            Err(error) if whole && error.kind == FileErrorKind::Incomplete => error,
            result => return result,
        };
        let path = again.target.clone();
        if self.to.stat(&path).await?.size <= source.size {
            return Err(error);
        }
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
        let folder = if folder.is_empty() { "/" } else { folder };
        let entries = self.to.list(folder).await?;
        // A link would be gone for good.
        let is_old = |entry: &&Entry| entry.name == name && entry.meta.kind == Kind::File;
        let Some(old) = entries.iter().find(is_old) else {
            return Err(error);
        };
        self.to.remove_file(&path).await?;
        let outcome = self.run(source, again, None).await?;
        if let Some(mode) = old.meta.mode {
            if let Err(error) = self.to.set_mode(&path, mode).await {
                tracing::debug!("the permissions are new: {error}");
            }
        }
        Ok(outcome)
    }

    /// Where a file that was started before goes on, if it can.
    async fn go_on(
        &self,
        source: &Meta,
        path: &str,
        found: Option<Meta>,
    ) -> Result<Option<Plan>, FileError> {
        let Some(started) = self.started.as_ref() else {
            return Ok(None);
        };
        let there = match started.target == path {
            true => found,
            false => look(self.to, &started.target).await?,
        };
        let Some(there) = there.filter(|there| there.kind == Kind::File) else {
            return Ok(None);
        };
        let size = there.size.unwrap_or_default();
        if !started.part && source.size.is_some_and(|source| size > source) {
            // Someone else wrote more to it.
            return Ok(None);
        }
        let offset = match same_source(started, source) {
            true => started.written.min(size),
            // Another file by now: from the beginning.
            false => 0,
        };
        // The part has a name of its own; the name of the file may be taken
        // since then.
        let free = found.is_none() || self.decision.is_some_and(|d| d != Decision::KeepBoth);
        if started.part && !free {
            return Ok(None);
        }
        Ok(Some(Plan {
            path: match started.part {
                true => path.to_owned(),
                false => started.target.clone(),
            },
            target: started.target.clone(),
            start: match offset {
                0 => Start::Over,
                offset => Start::At(offset),
            },
            replace: !started.part || found.is_some(),
        }))
    }

    /// Makes sure that the file `path` with `size` bytes ends as the source
    /// does at that place.
    async fn check_beginning(
        &self,
        path: &str,
        size: u64,
        whole: Option<u64>,
    ) -> Result<(), FileError> {
        let other = || FileError::new(FileErrorKind::NotTheSame, path);
        if whole.is_some_and(|whole| size > whole) {
            return Err(other());
        }
        let from = size.saturating_sub(TAIL);
        let (here, there) = futures_util::future::try_join(
            piece(self.from, &self.source, from, size),
            piece(self.to, path, from, size),
        )
        .await?;
        if here != there || here.len() as u64 != size - from {
            return Err(other());
        }
        Ok(())
    }

    /// Opens the target. A download gets a file of its own first, so that
    /// one that breaks does not cost the file that is there.
    async fn open(&self, plan: &mut Plan) -> Result<Box<dyn FileWriter>, FileError> {
        if self.direction == Direction::Upload
            || matches!(plan.start, Start::At(_))
            || plan.target != plan.path
        {
            return self.to.write(&plan.target, plan.start).await;
        }
        let to = self.to;
        let (folder, path) = (self.folder, &plan.path);
        let name = path.rsplit(['/', '\\']).next().unwrap_or(self.name);
        let (target, writer) = first_free(|number| async move {
            let part = to.join(folder, &part_name(name, number))?;
            let writer = to.write(&part, Start::New).await?;
            Ok((part, writer))
        })
        .await?;
        plan.target = target;
        Ok(writer)
    }

    async fn run(
        &self,
        source: Meta,
        mut plan: Plan,
        writer: Option<Box<dyn FileWriter>>,
    ) -> Result<Outcome, FileError> {
        let offset = match plan.start {
            Start::At(offset) => offset,
            _ => 0,
        };
        // The source first: nothing is lost if it cannot be read.
        let opened = self.from.read(&self.source, offset, source.size).await;
        let mut reader = match opened {
            Ok(reader) => reader,
            Err(error) => {
                if let Some(writer) = writer {
                    drop(writer);
                    let _ = self.to.remove_file(&plan.target).await;
                }
                return Err(error);
            }
        };
        let mut writer = match writer {
            Some(writer) => writer,
            None => self.open(&mut plan).await?,
        };
        let part = plan.target != plan.path;
        self.progress.start(Started {
            size: source.size,
            modified: source.modified,
            target: plan.target.clone(),
            part,
            created: part
                || plan.start == Start::New
                || (self.started.as_ref())
                    .is_some_and(|before| before.created && before.target == plan.target),
            written: offset,
        });
        let mut left = source.size.map(|size| size.saturating_sub(offset));
        let mut sent = 0;
        while left != Some(0) {
            let Some(mut piece) = reader.read().await? else {
                break;
            };
            if let Some(left) = &mut left {
                // It has grown; only what was there at the start counts.
                let most = usize::try_from(*left).unwrap_or(usize::MAX);
                piece.truncate(most);
                *left -= piece.len() as u64;
            }
            sent += piece.len() as u64;
            self.limiter.take(piece.len()).await;
            writer.write(piece).await?;
            let done = offset + writer.confirmed();
            self.progress.done.store(done, Ordering::Relaxed);
        }
        let (now, written) =
            futures_util::future::join(reader.meta(), writer.finish(source.modified)).await;
        let (now, written) = (now?, written?);
        let size = offset + sent;
        self.progress.done.store(size, Ordering::Relaxed);
        // Longer is a log that is written to: its beginning is fine.
        let shrunk = now.size < source.size;
        let changed = now.size == source.size && now.modified != source.modified;
        if shrunk || changed {
            self.give_up(&plan, part).await;
            return Err(FileError::new(FileErrorKind::Changed, &self.source));
        }
        let whole = source.size.is_none_or(|expected| expected == size);
        if !whole || written.size.is_some_and(|written| written != size) {
            self.give_up(&plan, part).await;
            let detail = format!("{:?} of {:?} bytes", written.size, source.size);
            return Err(FileError::new(FileErrorKind::Incomplete, detail));
        }
        if part {
            if !plan.replace {
                if let Some(target) = look(self.to, &plan.path).await? {
                    // Someone took the name meanwhile.
                    return Ok(Outcome::Ask(Conflict { source, target }));
                }
            }
            self.to.rename(&plan.target, &plan.path).await?;
        }
        Ok(Outcome::Done(size))
    }

    /// What was written is of no use for another try.
    async fn give_up(&self, plan: &Plan, part: bool) {
        {
            let started = &self.progress.started;
            let mut started = started.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(started) = started.as_mut() {
                // Not the same source as any: starts over.
                started.size = None;
            }
        }
        if part {
            if let Err(error) = self.to.remove_file(&plan.target).await {
                tracing::debug!("a part stays: {error}");
            }
        }
    }
}

/// The bytes `from..to` of a file.
async fn piece(fs: &dyn RemoteFs, path: &str, from: u64, to: u64) -> Result<Vec<u8>, FileError> {
    let wanted = usize::try_from(to - from).unwrap_or(usize::MAX);
    let mut bytes = Vec::with_capacity(wanted);
    if wanted == 0 {
        return Ok(bytes);
    }
    let mut reader = fs.read(path, from, Some(to)).await?;
    while bytes.len() < wanted {
        let Some(piece) = reader.read().await? else {
            break;
        };
        bytes.extend(piece);
    }
    bytes.truncate(wanted);
    Ok(bytes)
}

/// Removes what a transfer the user cancelled left behind.
pub async fn clean_up(to: &dyn RemoteFs, started: &Started) {
    if started.created {
        if let Err(error) = to.remove_file(&started.target).await {
            tracing::debug!("something stays of a cancelled transfer: {error}");
        }
    }
}

/// Something found in a folder.
pub struct Found {
    pub name: String,
    pub meta: Meta,
    /// Why it cannot be copied.
    pub problem: Option<FileError>,
}

/// Makes the folder `name` in `folder` and lists what goes into it. Links
/// to folders are not followed, so it cannot run in circles.
pub async fn look_into(
    from: &dyn RemoteFs,
    to: &dyn RemoteFs,
    source: &str,
    folder: &str,
    name: &str,
    top: bool,
) -> Result<(String, Vec<Found>), FileError> {
    if !top {
        from.check_folder(source).await?;
    }
    let entries = from.list(source).await?;
    let target = to.join(folder, &target_name(to, name)?)?;
    if let Err(error) = to.create_folder(&target).await {
        let there = match look(to, &target).await {
            Ok(Some(meta)) if meta.kind == Kind::Link && top => to.stat_target(&target).await.ok(),
            Ok(there) => there,
            Err(_) => None,
        };
        match there.map(|meta| meta.kind) {
            Some(Kind::Folder) => {}
            // It would lead out of the folder the user chose.
            Some(Kind::Link) => return Err(FileError::new(FileErrorKind::FolderLink, target)),
            Some(_) => return Err(FileError::new(FileErrorKind::NotAFolder, target)),
            None => return Err(error),
        }
    }
    let mut found = Vec::with_capacity(entries.len());
    for entry in entries {
        let mut meta = entry.meta;
        let mut problem = None;
        let error = |kind| Some(FileError::new(kind, &entry.name));
        if !name::is_plain(&entry.name) {
            problem = error(FileErrorKind::Name);
        } else if meta.kind == Kind::Link {
            let path = from.join(source, &entry.name)?;
            match from.stat_target(&path).await {
                Ok(behind) if behind.kind == Kind::Folder => {
                    problem = error(FileErrorKind::FolderLink);
                }
                Ok(behind) => meta = behind,
                Err(gone) if super::queue::is_lost(&gone) => return Err(gone),
                Err(gone) => problem = Some(gone),
            }
        }
        if problem.is_none() && meta.kind == Kind::Other {
            problem = error(FileErrorKind::Special);
        }
        found.push(Found {
            name: entry.name,
            meta,
            problem,
        });
    }
    Ok((target, found))
}
