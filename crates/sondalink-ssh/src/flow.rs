//! Reading and writing files over SFTP with many requests on their way at
//! the same time. One by one, each piece would wait for the line to go
//! there and back.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::{join4, BoxFuture};
use futures_util::stream::FuturesOrdered;
use futures_util::StreamExt as _;
use russh_sftp::client::error::Error;
use russh_sftp::client::rawsession::{PendingWrite, SftpResult};
use russh_sftp::client::RawSftpSession;
use russh_sftp::protocol::{Data, FileAttributes, SftpHandle, StatusCode};
use sondalink_core::files::{FileError, FileReader, FileWriter, Meta};
use tokio::time::Instant;

use crate::sftp::{file_error, meta};

/// Bytes of one file on their way at most. It is what a line of 1 Gbit/s
/// holds with a delay of about 60 ms.
const MOST_ON_THE_WAY: usize = 8 * 1024 * 1024;
/// Requests of a file at the start.
const FIRST: usize = 4;
/// Answers faster than this allow one more request on the way.
const QUICK: Duration = Duration::from_millis(700);
/// Slower ones mean that the line is full and requests only queue up. They
/// would run into the time limit, and a pause would take long.
const SLOW: Duration = Duration::from_secs(3);

/// How many requests are on their way, by how fast the answers come.
struct Pace {
    now: usize,
    most: usize,
}

impl Pace {
    fn new(piece: usize) -> Self {
        Self {
            now: FIRST,
            most: (MOST_ON_THE_WAY / piece.max(1)).clamp(FIRST, 256),
        }
    }

    fn answered(&mut self, after: Duration) {
        if after < QUICK {
            self.now = (self.now + 1).min(self.most);
        } else if after > SLOW {
            self.now = (self.now - self.now / 4).max(2);
        }
    }
}

/// Closes a file nobody waits for.
fn close_later(session: &Arc<RawSftpSession>, handle: &mut Option<SftpHandle>) {
    let (Some(handle), Ok(runtime)) = (handle.take(), tokio::runtime::Handle::try_current()) else {
        return;
    };
    let session = session.clone();
    runtime.spawn(async move {
        if let Err(error) = session.close(handle).await {
            tracing::debug!("a file was not closed: {error}");
        }
    });
}

struct Answer {
    from: u64,
    asked: u32,
    after: Duration,
    data: SftpResult<Data>,
}

pub(crate) struct Reader {
    session: Arc<RawSftpSession>,
    handle: Option<SftpHandle>,
    /// Where the next request starts.
    next: u64,
    /// Where the file is thought to end. What is there is asked for too,
    /// to be sure.
    end: Option<u64>,
    /// The end is being asked for.
    asked_end: bool,
    piece: u32,
    answers: FuturesOrdered<BoxFuture<'static, Answer>>,
    pace: Pace,
    done: bool,
}

impl Reader {
    pub fn new(
        session: Arc<RawSftpSession>,
        handle: SftpHandle,
        from: u64,
        end: Option<u64>,
        piece: u32,
    ) -> Self {
        Self {
            session,
            handle: Some(handle),
            next: from,
            end,
            asked_end: false,
            piece,
            answers: FuturesOrdered::new(),
            pace: Pace::new(piece as usize),
            done: false,
        }
    }

    fn handle(&self) -> Result<SftpHandle, FileError> {
        self.handle.clone().ok_or_else(FileError::closed)
    }

    fn ask(&mut self) -> Result<(), FileError> {
        let end = self.end.unwrap_or(self.next);
        while self.answers.len() < self.pace.now && !self.asked_end {
            let from = self.next;
            let left = end.saturating_sub(from);
            self.asked_end = left == 0;
            let asked = match u32::try_from(left) {
                Ok(0) => self.piece,
                Ok(left) => left.min(self.piece),
                Err(_) => self.piece,
            };
            self.next = from.saturating_add(asked.into());
            let (session, handle) = (self.session.clone(), self.handle()?);
            let start = Instant::now();
            self.answers.push_back(Box::pin(async move {
                let data = session.read(handle, from, asked).await;
                Answer {
                    from,
                    asked,
                    after: start.elapsed(),
                    data,
                }
            }));
        }
        Ok(())
    }

    /// Goes on from `next`, whatever was asked for already.
    fn start_at(&mut self, next: u64) {
        self.answers.clear();
        self.next = next;
        self.asked_end = false;
    }
}

#[async_trait]
impl FileReader for Reader {
    async fn read(&mut self) -> Result<Option<Vec<u8>>, FileError> {
        if self.done {
            return Ok(None);
        }
        if self.end.is_none() {
            self.end = self.meta().await?.size;
        }
        self.ask()?;
        let Some(answer) = self.answers.next().await else {
            return Err(FileError::closed());
        };
        self.pace.answered(answer.after);
        let data = match answer.data {
            Ok(data) if !data.data.is_empty() => data.data,
            Err(Error::Status(status)) if status.status_code != StatusCode::Eof => {
                return Err(file_error(Error::Status(status)));
            }
            Ok(_) | Err(Error::Status(_)) => {
                self.done = true;
                self.answers.clear();
                return Ok(None);
            }
            Err(error) => return Err(file_error(error)),
        };
        let got = u32::try_from(data.len()).unwrap_or(u32::MAX);
        if got > answer.asked {
            return Err(file_error(Error::UnexpectedPacket));
        }
        let reached = answer.from.saturating_add(got.into());
        let end = self.end.unwrap_or_default();
        if reached > end {
            // It has grown.
            self.end = Some(reached);
            self.start_at(reached);
        } else if got < answer.asked {
            // The server gives less at once.
            self.piece = got.max(1024);
            self.pace.most = Pace::new(self.piece as usize).most;
            self.start_at(reached);
        }
        // The next ones go out while this one is written.
        self.ask()?;
        Ok(Some(data))
    }

    async fn meta(&mut self) -> Result<Meta, FileError> {
        let told = self.session.fstat(self.handle()?).await;
        told.map(|told| meta(&told.attrs, "")).map_err(file_error)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        close_later(&self.session, &mut self.handle);
    }
}

struct Sent {
    bytes: u64,
    at: Instant,
    answer: PendingWrite,
}

pub(crate) struct Writer {
    session: Arc<RawSftpSession>,
    handle: Option<SftpHandle>,
    next: u64,
    piece: usize,
    sent: VecDeque<Sent>,
    confirmed: u64,
    pace: Pace,
}

impl Writer {
    pub fn new(
        session: Arc<RawSftpSession>,
        handle: SftpHandle,
        from: u64,
        largest: usize,
    ) -> Self {
        Self {
            session,
            handle: Some(handle),
            next: from,
            piece: largest,
            sent: VecDeque::new(),
            confirmed: 0,
            pace: Pace::new(largest),
        }
    }

    /// Waits for the oldest answer.
    async fn oldest(&mut self) -> Result<(), FileError> {
        // It stays in the list, so that giving up here loses nothing.
        let Some(sent) = self.sent.front_mut() else {
            return Ok(());
        };
        let result = (&mut sent.answer).await;
        let (bytes, after) = (sent.bytes, sent.at.elapsed());
        self.sent.pop_front();
        result.map_err(file_error)?;
        self.confirmed += bytes;
        self.pace.answered(after);
        Ok(())
    }
}

#[async_trait]
impl FileWriter for Writer {
    fn piece(&self) -> usize {
        self.piece
    }

    async fn write(&mut self, piece: Vec<u8>) -> Result<(), FileError> {
        while self.sent.len() >= self.pace.now {
            self.oldest().await?;
        }
        let handle = self.handle.as_ref().ok_or_else(FileError::closed)?;
        for part in piece.chunks(self.piece.max(1)) {
            let answer = self
                .session
                .write_nowait(handle, self.next, part)
                .map_err(file_error)?;
            let bytes = part.len() as u64;
            self.next += bytes;
            self.sent.push_back(Sent {
                bytes,
                at: Instant::now(),
                answer,
            });
        }
        Ok(())
    }

    fn confirmed(&self) -> u64 {
        self.confirmed
    }

    async fn finish(&mut self, modified: Option<i64>) -> Result<Meta, FileError> {
        let handle = self.handle.take().ok_or_else(FileError::closed)?;
        let session = self.session.clone();
        let seconds = modified.and_then(|modified| u32::try_from(modified).ok());
        let dates = FileAttributes {
            atime: seconds,
            mtime: seconds,
            ..FileAttributes::empty()
        };
        // All of it goes out at once, in this order. Many small files
        // would wait for each answer otherwise.
        let date = async {
            if seconds.is_some() {
                if let Err(error) = session.fsetstat(handle.clone(), dates).await {
                    tracing::debug!("no date for a file: {error}");
                }
            }
        };
        let written = async {
            while !self.sent.is_empty() {
                self.oldest().await?;
            }
            Ok::<(), FileError>(())
        };
        let told = session.fstat(handle.clone());
        let closed = session.close(handle.clone());
        let ((), told, closed, written) = join4(date, told, closed, written).await;
        written?;
        closed.map_err(file_error)?;
        told.map(|told| meta(&told.attrs, "")).map_err(file_error)
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        close_later(&self.session, &mut self.handle);
    }
}
