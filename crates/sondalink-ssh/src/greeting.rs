//! A connection that keeps the first bytes the server sent. They tell a
//! server that hangs up from one that does not speak SSH at all.

use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

const KEPT: usize = 256;

#[derive(Debug, Clone, Default)]
pub(crate) struct Greeting(Arc<Mutex<Vec<u8>>>);

impl Greeting {
    /// The first line of a server that is no SSH server; `None` if it is
    /// one or said nothing.
    pub fn of_another_protocol(&self) -> Option<String> {
        let first = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let text = String::from_utf8_lossy(&first);
        // An SSH server may send other lines before its version.
        if first.is_empty() || text.lines().any(|line| line.starts_with("SSH-")) {
            return None;
        }
        Some(text.lines().next().unwrap_or_default().to_owned())
    }

    /// True when it keeps no more.
    fn keep(&self, bytes: &[u8]) -> bool {
        let mut first = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let room = KEPT.saturating_sub(first.len());
        first.extend(bytes.iter().take(room));
        first.len() >= KEPT
    }
}

pub(crate) struct Greeted {
    stream: TcpStream,
    greeting: Greeting,
    /// Nothing more to keep; the rest passes without a lock.
    full: bool,
}

impl Greeted {
    pub fn new(stream: TcpStream) -> (Self, Greeting) {
        let greeting = Greeting::default();
        let greeted = Self {
            stream,
            greeting: greeting.clone(),
            full: false,
        };
        (greeted, greeting)
    }
}

impl AsyncRead for Greeted {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buf);
        if !self.full {
            let new = buf.filled().get(before..).unwrap_or_default();
            self.full = self.greeting.keep(new);
        }
        result
    }
}

impl AsyncWrite for Greeted {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_protocols_are_told_apart() {
        let said = |text: &str| {
            let greeting = Greeting::default();
            greeting.keep(text.as_bytes());
            greeting.of_another_protocol()
        };
        assert_eq!(said(""), None);
        assert_eq!(said("SSH-2.0-OpenSSH_9.9\r\n"), None);
        assert_eq!(said("Hello\r\nSSH-2.0-x\r\n"), None);
        assert_eq!(said("220 FTP\r\n").as_deref(), Some("220 FTP"));
    }
}
