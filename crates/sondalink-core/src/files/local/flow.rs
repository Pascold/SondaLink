//! Reading and writing files of this computer. The disk works on threads
//! that may block, and hands pieces over through short queues: a slow
//! network stops the reading, a slow disk stops the network.

use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use tokio::sync::{mpsc, oneshot};

use super::{meta_of, FileError, FileErrorKind, FileReader, FileWriter, Kind, Meta, Start};

const PIECE: usize = 256 * 1024;
/// Pieces between the disk and the network at most.
const WAITING: usize = 8;
/// A file of this size is made safe on the disk before it gets its name.
/// For small ones that would take longer than the transfer.
const WORTH_SYNC: u64 = 1024 * 1024;

pub struct Reader {
    file: Arc<File>,
    pieces: mpsc::Receiver<io::Result<Vec<u8>>>,
}

impl Reader {
    /// Blocks. Must be called where tokio is.
    pub fn open(path: &Path, from: u64, size: Option<u64>) -> Result<Self, FileError> {
        let mut file = File::open(path)?;
        // Reading a pipe could wait for ever.
        if !file.metadata()?.is_file() {
            return Err(FileError::new(FileErrorKind::Special, path.display()));
        }
        if from > 0 {
            file.seek(SeekFrom::Start(from))?;
        }
        let file = Arc::new(file);
        let source = file.clone();
        let (sender, pieces) = mpsc::channel(WAITING);
        // One byte more, so that the end is found without another piece.
        let left = size.map_or(u64::MAX, |size| size.saturating_sub(from).saturating_add(1));
        let room = usize::try_from(left).unwrap_or(PIECE).min(PIECE);
        tokio::task::spawn_blocking(move || loop {
            let mut piece = Vec::with_capacity(room);
            let read = (&*source).take(PIECE as u64).read_to_end(&mut piece);
            let end = !matches!(read, Ok(PIECE));
            let sent = match read {
                Ok(0) => Ok(()),
                Ok(_) => sender.blocking_send(Ok(piece)),
                Err(error) => sender.blocking_send(Err(error)),
            };
            if end || sent.is_err() {
                break;
            }
        });
        Ok(Self { file, pieces })
    }
}

#[async_trait]
impl FileReader for Reader {
    async fn read(&mut self) -> Result<Option<Vec<u8>>, FileError> {
        Ok(self.pieces.recv().await.transpose()?)
    }

    async fn meta(&mut self) -> Result<Meta, FileError> {
        let file = self.file.clone();
        super::blocking(move || Ok(meta_of(&file.metadata()?))).await
    }
}

enum Order {
    Write(Vec<u8>),
    Finish(Option<i64>, oneshot::Sender<Result<Meta, FileError>>),
}

pub struct Writer {
    orders: mpsc::Sender<Order>,
    written: Arc<AtomicU64>,
    failure: Arc<Mutex<Option<FileError>>>,
}

impl Writer {
    /// Blocks. Must be called where tokio is.
    pub fn open(path: &Path, start: Start) -> Result<Self, FileError> {
        let mut options = File::options();
        options.write(true);
        match start {
            Start::New => options.create_new(true),
            Start::Over => options.create(true).truncate(true),
            Start::At(_) => &mut options,
        };
        let mut file = options.open(path)?;
        if let Start::At(from) = start {
            file.seek(SeekFrom::Start(from))?;
        }
        if !file.metadata()?.is_file() {
            return Err(FileError::new(FileErrorKind::Special, path.display()));
        }
        let (orders, receiver) = mpsc::channel(WAITING);
        let written = Arc::new(AtomicU64::new(0));
        let failure = Arc::default();
        tokio::task::spawn_blocking({
            let (written, failure) = (written.clone(), Arc::clone(&failure));
            move || work(file, receiver, &written, &failure)
        });
        Ok(Self {
            orders,
            written,
            failure,
        })
    }

    async fn order(&self, order: Order) -> Result<(), FileError> {
        if self.orders.send(order).await.is_ok() {
            return Ok(());
        }
        Err(self.failure())
    }

    /// Why the thread is gone.
    fn failure(&self) -> FileError {
        let mut failure = self.failure.lock().unwrap_or_else(PoisonError::into_inner);
        let taken = failure.take();
        taken.unwrap_or_else(|| FileError::new(FileErrorKind::Other, "the file is closed"))
    }
}

fn work(
    mut file: File,
    mut orders: mpsc::Receiver<Order>,
    written: &AtomicU64,
    failure: &Mutex<Option<FileError>>,
) {
    while let Some(order) = orders.blocking_recv() {
        match order {
            Order::Write(piece) => {
                if let Err(error) = file.write_all(&piece) {
                    *failure.lock().unwrap_or_else(PoisonError::into_inner) = Some(error.into());
                    return;
                }
                written.fetch_add(piece.len() as u64, Ordering::Relaxed);
            }
            Order::Finish(modified, answer) => {
                let _ = answer.send(finish(file, modified).map_err(FileError::from));
                return;
            }
        }
    }
}

fn finish(file: File, modified: Option<i64>) -> io::Result<Meta> {
    if let Some(time) = modified.and_then(time_of) {
        if let Err(error) = file.set_modified(time) {
            tracing::debug!("no date for a file: {error}");
        }
    }
    let metadata = file.metadata()?;
    if metadata.len() >= WORTH_SYNC {
        file.sync_all()?;
    }
    Ok(meta_of(&metadata))
}

fn time_of(seconds: i64) -> Option<SystemTime> {
    let away = Duration::from_secs(seconds.unsigned_abs());
    match seconds >= 0 {
        true => UNIX_EPOCH.checked_add(away),
        false => UNIX_EPOCH.checked_sub(away),
    }
}

#[async_trait]
impl FileWriter for Writer {
    fn piece(&self) -> usize {
        PIECE
    }

    async fn write(&mut self, piece: Vec<u8>) -> Result<(), FileError> {
        self.order(Order::Write(piece)).await
    }

    fn confirmed(&self) -> u64 {
        self.written.load(Ordering::Relaxed)
    }

    async fn finish(&mut self, modified: Option<i64>) -> Result<Meta, FileError> {
        let (answer, answered) = oneshot::channel();
        self.order(Order::Finish(modified, answer)).await?;
        let meta = answered.await.unwrap_or_else(|_| Err(self.failure()))?;
        debug_assert_eq!(meta.kind, Kind::File);
        Ok(meta)
    }
}
