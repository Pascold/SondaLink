//! Files on a server over FTP. One connection does one thing at a time.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use sondalink_core::connect::{ConnectError, ErrorKind};
use sondalink_core::files::{
    name, Capabilities, Entry, FileError, FileErrorKind, FileReader, FileWriter, Meta, RemoteFs,
    Start,
};
use sondalink_core::reach::io_error;
use tokio::io::AsyncWriteExt as _;
use tokio::sync::{watch, Mutex, OwnedMutexGuard};

use crate::client::{read, Client, Data, ANSWER_LIMIT, FINISH_LIMIT};
use crate::error::Fault;

/// Bytes read from the network and written to it at a time.
const PIECE: usize = 128 * 1024;

type Guard = OwnedMutexGuard<Option<Client>>;
type Doing<'a, T> = Pin<Box<dyn Future<Output = Result<T, Fault>> + Send + 'a>>;

/// The connection for commands, which everyone has to wait for.
#[derive(Clone)]
pub(crate) struct Control {
    /// `None` once it is lost.
    pub client: Arc<Mutex<Option<Client>>>,
    /// Why it ended.
    pub ending: Arc<watch::Sender<Option<ConnectError>>>,
}

fn stopped(error: impl ToString) -> FileError {
    FileError::new(FileErrorKind::Closed, error)
}

/// The error of `fault`. If nobody knows any more what the server would
/// say next, the connection is over: the next answer could belong to
/// another question.
pub(crate) fn settle(
    fault: Fault,
    client: &mut Option<Client>,
    ending: &watch::Sender<Option<ConnectError>>,
) -> FileError {
    if let Some(lost) = fault.lost {
        *client = None;
        end(ending, *lost);
    }
    fault.error
}

/// Only the first reason counts.
pub(crate) fn end(ending: &watch::Sender<Option<ConnectError>>, error: ConnectError) {
    ending.send_if_modified(|ended| {
        let first = ended.is_none();
        if first {
            *ended = Some(error);
        }
        first
    });
}

impl Control {
    pub fn new(client: Client) -> Self {
        Self {
            client: Arc::new(Mutex::new(Some(client))),
            ending: Arc::default(),
        }
    }

    fn lost(&self) -> FileError {
        let ended = self.ending.borrow();
        stopped(ended.as_ref().map_or("", |error| &*error.detail))
    }

    /// Does something with the connection once it is free. It is done to
    /// its end even if nobody waits for it any more, as an answer that is
    /// not read would be taken for that to the next command.
    async fn run<T, F>(&self, work: F) -> Result<T, FileError>
    where
        T: Send + 'static,
        F: for<'a> FnOnce(&'a mut Client) -> Doing<'a, T> + Send + 'static,
    {
        self.run_with(self.free().await, work)
            .await
            .map(|(result, _)| result)
    }

    /// Waits until nobody uses the connection.
    async fn free(&self) -> Guard {
        self.client.clone().lock_owned().await
    }

    /// The same, and keeps the connection for what comes next.
    async fn run_with<T, F>(&self, mut guard: Guard, work: F) -> Result<(T, Guard), FileError>
    where
        T: Send + 'static,
        F: for<'a> FnOnce(&'a mut Client) -> Doing<'a, T> + Send + 'static,
    {
        let lost = self.lost();
        let ending = self.ending.clone();
        let task = tokio::spawn(async move {
            let client = guard.as_mut().ok_or(lost)?;
            match work(client).await {
                Ok(result) => Ok((result, guard)),
                Err(fault) => Err(settle(fault, &mut guard, &ending)),
            }
        });
        task.await.unwrap_or_else(|error| Err(stopped(error)))
    }

    pub async fn closed(&self) -> ConnectError {
        let mut ending = self.ending.subscribe();
        let ended = ending.wait_for(Option::is_some).await;
        let error = ended.ok().and_then(|error| error.clone());
        error.unwrap_or_else(|| ConnectError::new(ErrorKind::Closed, ""))
    }
}

/// The files of a server.
pub(crate) struct Ftp {
    control: Control,
    home: String,
    chmod: bool,
    exact: AtomicBool,
}

impl Ftp {
    pub async fn new(control: Control) -> Result<Self, ConnectError> {
        let client = control.client.lock().await;
        let Some((home, chmod, exact)) = client
            .as_ref()
            .map(|client| (client.home.clone(), client.chmod, client.lists_exactly()))
        else {
            drop(client);
            return Err(control.closed().await);
        };
        drop(client);
        Ok(Self {
            control,
            home,
            chmod,
            exact: AtomicBool::new(exact),
        })
    }
}

#[async_trait]
impl RemoteFs for Ftp {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            chmod: self.chmod,
            symlink: false,
            trash: false,
        }
    }

    fn lists_exactly(&self) -> bool {
        self.exact.load(Ordering::Relaxed)
    }

    fn allows(&self, name: &str) -> bool {
        // A line break would start another command.
        name::is_plain(name) && !name.contains(['\r', '\n'])
    }

    async fn check_folder(&self, folder: &str) -> Result<(), FileError> {
        let folder = folder.to_owned();
        self.control
            .run(|client| Box::pin(async move { client.check_folder(&folder).await }))
            .await
    }

    async fn read(
        &self,
        path: &str,
        from: u64,
        _size: Option<u64>,
    ) -> Result<Box<dyn FileReader>, FileError> {
        let source = path.to_owned();
        let (data, guard) = self
            .control
            .run_with(self.control.free().await, move |client| {
                Box::pin(async move { client.start_read(&source, from).await })
            })
            .await?;
        Ok(Box::new(Reader {
            open: Some((data, guard)),
            control: self.control.clone(),
            path: path.to_owned(),
        }))
    }

    async fn write(&self, path: &str, start: Start) -> Result<Box<dyn FileWriter>, FileError> {
        let target = path.to_owned();
        let (data, guard) = self
            .control
            .run_with(self.control.free().await, move |client| {
                Box::pin(async move { client.start_write(&target, start).await })
            })
            .await?;
        Ok(Box::new(Writer {
            open: Some((data, guard)),
            control: self.control.clone(),
            path: path.to_owned(),
            sent: 0,
        }))
    }

    async fn home(&self) -> Result<String, FileError> {
        Ok(self.home.clone())
    }

    async fn list(&self, folder: &str) -> Result<Vec<Entry>, FileError> {
        let folder = folder.to_owned();
        let (entries, exact) = self
            .control
            .run(|client| {
                Box::pin(async move {
                    let entries = client.list(&folder).await?;
                    Ok((entries, client.lists_exactly()))
                })
            })
            .await?;
        self.exact.store(exact, Ordering::Relaxed);
        Ok(entries)
    }

    async fn stat(&self, path: &str) -> Result<Meta, FileError> {
        let path = path.to_owned();
        self.control
            .run(|client| Box::pin(async move { client.stat(&path).await }))
            .await
    }

    async fn stat_target(&self, path: &str) -> Result<Meta, FileError> {
        let path = path.to_owned();
        self.control
            .run(|client| Box::pin(async move { client.stat_target(&path).await }))
            .await
    }

    async fn read_link(&self, path: &str) -> Result<String, FileError> {
        let path = path.to_owned();
        self.control
            .run(|client| Box::pin(async move { client.read_link(&path).await }))
            .await
    }

    async fn create_folder(&self, path: &str) -> Result<(), FileError> {
        let path = path.to_owned();
        self.control
            .run(|client| Box::pin(async move { client.create_folder(&path).await }))
            .await
    }

    async fn create_file(&self, path: &str) -> Result<(), FileError> {
        let mut writer = self.write(path, Start::New).await?;
        writer.finish(None).await.map(drop)
    }

    async fn create_link(&self, path: &str, _target: &str) -> Result<(), FileError> {
        Err(FileError::new(FileErrorKind::Unsupported, path))
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), FileError> {
        let (from, to) = (from.to_owned(), to.to_owned());
        self.control
            .run(|client| Box::pin(async move { client.rename(&from, &to).await }))
            .await
    }

    async fn remove_file(&self, path: &str) -> Result<(), FileError> {
        let path = path.to_owned();
        self.control
            .run(|client| Box::pin(async move { client.remove_file(&path).await }))
            .await
    }

    async fn remove_folder(&self, path: &str) -> Result<(), FileError> {
        let path = path.to_owned();
        self.control
            .run(|client| Box::pin(async move { client.remove_folder(&path).await }))
            .await
    }

    async fn set_mode(&self, path: &str, mode: u32) -> Result<(), FileError> {
        let path = path.to_owned();
        self.control
            .run(move |client| Box::pin(async move { client.set_mode(&path, mode).await }))
            .await
    }

    async fn closed(&self) -> ConnectError {
        self.control.closed().await
    }
}

/// An open file and the connection it keeps busy. Dropped in this order,
/// so the next command finds out that an answer is still to come.
type Open = (Data, Guard);

struct Reader {
    /// `None` at the end.
    open: Option<Open>,
    control: Control,
    path: String,
}

impl Reader {
    /// Reads the answer that the server sent everything.
    async fn finish(&mut self) -> Result<(), FileError> {
        let Some((data, guard)) = self.open.take() else {
            return Ok(());
        };
        let finished = self.control.run_with(guard, |_| Box::pin(finish(data)));
        finished.await.map(drop)
    }
}

async fn finish(data: Data) -> Result<(), Fault> {
    match tokio::time::timeout(FINISH_LIMIT, data.finish()).await {
        Ok(result) => Ok(result?),
        Err(_) => Err(Fault::silent()),
    }
}

#[async_trait]
impl FileReader for Reader {
    async fn read(&mut self) -> Result<Option<Vec<u8>>, FileError> {
        let Some((data, _)) = self.open.as_mut() else {
            return Ok(None);
        };
        let mut piece = Vec::with_capacity(PIECE);
        let mut got = read(data, &mut piece, PIECE).await;
        // Encrypted data comes in small pieces; what is there already goes
        // along.
        while matches!(got, Ok(1..)) && piece.len() < PIECE {
            let most = PIECE - piece.len();
            tokio::select! {
                biased;
                more = read(data, &mut piece, most) => got = more,
                () = std::future::ready(()) => break,
            }
        }
        match got {
            Ok(_) if !piece.is_empty() => Ok(Some(piece)),
            Ok(_) => self.finish().await.map(|()| None),
            Err(fault) => {
                let Some((data, mut guard)) = self.open.take() else {
                    return Err(fault.error);
                };
                drop(data);
                Err(settle(fault, &mut guard, &self.control.ending))
            }
        }
    }

    async fn meta(&mut self) -> Result<Meta, FileError> {
        // Usually only the end is left. A file that grows may have more,
        // which nobody wants.
        self.read().await?;
        drop(self.open.take());
        let path = self.path.clone();
        self.control
            .run(|client| Box::pin(async move { client.stat_target(&path).await }))
            .await
    }
}

struct Writer {
    open: Option<Open>,
    control: Control,
    path: String,
    sent: u64,
}

/// Given up. The end of the connection for the data is said properly, and
/// the answer to it is read: some servers hang up otherwise.
impl Drop for Writer {
    fn drop(&mut self) {
        let Some((data, mut guard)) = self.open.take() else {
            return;
        };
        // None while the program ends.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let ending = self.control.ending.clone();
        runtime.spawn(async move {
            if let Err(fault) = finish(data).await {
                settle(fault, &mut guard, &ending);
            }
        });
    }
}

#[async_trait]
impl FileWriter for Writer {
    fn piece(&self) -> usize {
        PIECE
    }

    async fn write(&mut self, piece: Vec<u8>) -> Result<(), FileError> {
        let Some((data, _)) = self.open.as_mut() else {
            return Err(self.control.lost());
        };
        let error = match tokio::time::timeout(ANSWER_LIMIT, data.write_all(&piece)).await {
            Ok(Ok(())) => {
                self.sent += piece.len() as u64;
                return Ok(());
            }
            Ok(Err(error)) => io_error(&error),
            Err(error) => ConnectError::new(ErrorKind::TimedOut, error),
        };
        let mut fault = Fault::lost(error);
        let Some((data, mut guard)) = self.open.take() else {
            return Err(fault.error);
        };
        // Such as a full disk.
        if let Some(why) = match guard.as_mut() {
            Some(client) => client.why().await,
            None => None,
        } {
            fault.error = why;
        }
        drop(data);
        Err(settle(fault, &mut guard, &self.control.ending))
    }

    /// The server confirms nothing before the end. A file that is
    /// continued goes on at the size the server has then.
    fn confirmed(&self) -> u64 {
        self.sent
    }

    async fn finish(&mut self, modified: Option<i64>) -> Result<Meta, FileError> {
        let Some((data, guard)) = self.open.take() else {
            return Err(self.control.lost());
        };
        let path = self.path.clone();
        let finished = self.control.run_with(guard, move |client| {
            Box::pin(async move {
                finish(data).await?;
                client.written(&path, modified).await
            })
        });
        finished.await.map(|(meta, _)| meta)
    }
}
