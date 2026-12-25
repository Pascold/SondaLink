//! Terminals on a server: what a protocol gives, and how their output gets
//! to the window without flooding it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::connect::{ConnectError, ErrorKind, ServerInfo};
use crate::files::RemoteFs;
use crate::tunnel::{RemoteListener, Stream};

/// Output is sent to the window at most this often, unless there is a lot.
const TICK: Duration = Duration::from_millis(12);
/// The most output sent at once: the window draws between two pieces.
const PIECE: usize = 64 * 1024;
/// With this much output the window has not shown yet, no more is read
/// from the server. It is also what comes after a Ctrl+C at most, besides
/// what is on its way in the network.
const MOST_UNSEEN: usize = 512 * 1024;

/// The size of a terminal in characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Size {
    pub cols: u32,
    pub rows: u32,
}

impl Size {
    /// The size, or the nearest one that makes sense.
    pub fn sane(self) -> Size {
        Size {
            cols: self.cols.clamp(2, 2000),
            rows: self.rows.clamp(1, 2000),
        }
    }
}

/// Why there is no more output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Ended {
    /// The shell ended, with this status if the server told it.
    Exited { status: Option<u32> },
    /// The connection was lost.
    Lost { error: ConnectError },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Data(Vec<u8>),
    Ended(Ended),
}

/// What the user does in a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Data(Vec<u8>),
    Resize(Size),
}

#[async_trait]
pub trait ShellReader: Send {
    /// The next output. May be given up while it waits, without losing any.
    async fn read(&mut self) -> Output;
}

#[async_trait]
pub trait ShellWriter: Send {
    /// Waits while the server takes no input.
    async fn write(&mut self, data: Vec<u8>) -> Result<(), ConnectError>;
    async fn resize(&mut self, size: Size) -> Result<(), ConnectError>;
}

/// A shell on the server. Its two halves do not wait for each other: a
/// long paste must not stop the output that makes room for it.
pub struct Shell {
    pub reader: Box<dyn ShellReader>,
    pub writer: Box<dyn ShellWriter>,
}

/// A connection that is logged in and can have several shells, and files
/// beside them.
#[async_trait]
pub trait Link: Send + Sync {
    fn server(&self) -> &ServerInfo;
    async fn shell(&self, size: Size) -> Result<Shell, ConnectError>;
    /// Opens the files of the server.
    async fn files(&self) -> Result<Arc<dyn RemoteFs>, ConnectError>;
    /// Lets the server open a connection to `host`, for a tunnel.
    async fn dial(&self, _host: &str, _port: u16) -> Result<Box<dyn Stream>, ConnectError> {
        Err(ConnectError::new(ErrorKind::NoTunnels, ""))
    }
    /// Lets the server listen on one of its ports, for a tunnel.
    async fn listen(
        &self,
        _host: &str,
        _port: u16,
    ) -> Result<Box<dyn RemoteListener>, ConnectError> {
        Err(ConnectError::new(ErrorKind::NoTunnels, ""))
    }
    /// Waits until the connection is lost, and says why.
    async fn closed(&self) -> ConnectError {
        std::future::pending().await
    }
    /// Says goodbye to the server.
    async fn close(&self);
}

/// Counts the output the window has not shown yet.
#[derive(Debug, Default)]
pub struct Flow {
    unseen: Mutex<usize>,
    seen: Notify,
}

impl Flow {
    fn unseen(&self) -> MutexGuard<'_, usize> {
        self.unseen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The window has shown `bytes` of the output.
    pub fn confirm(&self, bytes: usize) {
        let mut unseen = self.unseen();
        *unseen = unseen.saturating_sub(bytes);
        drop(unseen);
        self.seen.notify_one();
    }
}

/// Moves the output of a shell to `send` until it ends. What comes in
/// small bits is sent together, and reading stops while the window is
/// behind.
pub(crate) async fn pump(
    reader: &mut dyn ShellReader,
    flow: &Flow,
    send: &(dyn Fn(Vec<u8>) + Send + Sync),
) -> Ended {
    let mut piece: Vec<u8> = Vec::new();
    // The first output after a pause goes at once: it is what was typed.
    let mut due = Instant::now();
    let flush = |piece: &mut Vec<u8>| {
        *flow.unseen() += piece.len();
        send(std::mem::take(piece));
    };
    loop {
        if piece.len() >= PIECE {
            due = Instant::now();
        }
        let room = *flow.unseen() + piece.len() < MOST_UNSEEN;
        tokio::select! {
            biased;
            () = tokio::time::sleep_until(due), if !piece.is_empty() => {
                flush(&mut piece);
                due = Instant::now() + TICK;
            }
            () = flow.seen.notified(), if !room => {}
            output = reader.read(), if room => match output {
                Output::Data(data) if piece.is_empty() => piece = data,
                Output::Data(data) => piece.extend_from_slice(&data),
                Output::Ended(ended) => {
                    if !piece.is_empty() {
                        flush(&mut piece);
                    }
                    return ended;
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;

    /// Output that never ends, or a few bytes and then the end.
    struct Source {
        left: usize,
        read: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl ShellReader for Source {
        async fn read(&mut self) -> Output {
            tokio::task::yield_now().await;
            if self.left == 0 {
                return Output::Ended(Ended::Exited { status: Some(0) });
            }
            let size = self.left.min(1000);
            self.left -= size;
            self.read.fetch_add(size, Ordering::Relaxed);
            Output::Data(vec![b'y'; size])
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_window_that_is_behind_stops_the_reading() {
        let read = Arc::new(AtomicUsize::new(0));
        let mut source = Source {
            left: usize::MAX,
            read: read.clone(),
        };
        let flow = Arc::new(Flow::default());
        let sent = Arc::new(Mutex::new(Vec::new()));
        let (task_flow, task_sent) = (flow.clone(), sent.clone());
        let task = tokio::spawn(async move {
            let send = |piece: Vec<u8>| task_sent.lock().unwrap().push(piece.len());
            pump(&mut source, &task_flow, &send).await
        });
        tokio::time::sleep(Duration::from_secs(5)).await;
        let stopped = read.load(Ordering::Relaxed);
        assert!((MOST_UNSEEN..MOST_UNSEEN + PIECE).contains(&stopped));
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(read.load(Ordering::Relaxed), stopped);
        assert!(sent.lock().unwrap().iter().all(|&len| len < PIECE + 1000));

        // It goes on as far as the window has caught up.
        flow.confirm(100_000);
        tokio::time::sleep(Duration::from_secs(5)).await;
        let more = read.load(Ordering::Relaxed) - stopped;
        assert!((99_000..101_000).contains(&more), "{more}");
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_lost_at_the_end() {
        let mut source = Source {
            left: 3500,
            read: Arc::default(),
        };
        let sent = Mutex::new(Vec::new());
        let send = |piece: Vec<u8>| sent.lock().unwrap().extend(piece);
        let ended = pump(&mut source, &Flow::default(), &send).await;
        assert_eq!(ended, Ended::Exited { status: Some(0) });
        assert_eq!(sent.lock().unwrap().len(), 3500);
    }

    #[test]
    fn confirming_too_much_does_no_harm() {
        let flow = Flow::default();
        flow.confirm(10);
        assert_eq!(*flow.unseen(), 0);
    }

    #[test]
    fn sizes_are_sane() {
        let size = Size { cols: 0, rows: 0 }.sane();
        assert_eq!((size.cols, size.rows), (2, 1));
    }
}
