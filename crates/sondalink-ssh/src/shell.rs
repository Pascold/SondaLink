//! Shells on a connection.

use std::future::Future;
use std::sync::PoisonError;
use std::time::Duration;

use async_trait::async_trait;
use russh::client::{Handle, Msg};
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf, Pty};
use sondalink_core::connect::{ConnectError, ErrorKind};
use sondalink_core::terminal::{Ended, Output, Shell, ShellReader, ShellWriter, Size};

use crate::connection::{ssh_error, Client, Ending};

/// How long the server may take to start a shell.
const LIMIT: Duration = Duration::from_secs(30);
/// What programs on the server take the terminal for.
const TERM: &str = "xterm-256color";

fn no_shell(detail: impl ToString) -> ConnectError {
    ConnectError::new(ErrorKind::NoShell, detail)
}

/// Opens a shell with a terminal of `size`.
pub(crate) async fn open(
    handle: &Handle<Client>,
    ending: Ending,
    size: Size,
) -> Result<Shell, ConnectError> {
    tokio::time::timeout(LIMIT, start(handle, ending, size))
        .await
        .unwrap_or_else(|error| Err(ConnectError::new(ErrorKind::TimedOut, error)))
}

async fn start(handle: &Handle<Client>, ending: Ending, size: Size) -> Result<Shell, ConnectError> {
    let channel = handle.channel_open_session().await.map_err(|e| match e {
        russh::Error::ChannelOpenFailure(_) => no_shell(e),
        e => ssh_error(&e),
    })?;
    let (reader, channel) = channel.split();
    let mut reader = Reader {
        channel: reader,
        early: Vec::new(),
        status: None,
        ending,
    };
    // Most servers ignore this one, which does no harm.
    sent(channel.set_env(false, "COLORTERM", "truecolor")).await?;
    // Backspace deletes a whole letter, also one of several bytes.
    let modes = [(Pty::IUTF8, 1)];
    sent(channel.request_pty(true, TERM, size.cols, size.rows, 0, 0, &modes)).await?;
    reader.agreed("the server gives no terminal").await?;
    sent(channel.request_shell(true)).await?;
    reader.agreed("the server starts no shell").await?;
    Ok(Shell {
        reader: Box::new(reader),
        writer: Box::new(Writer { channel }),
    })
}

async fn sent(request: impl Future<Output = Result<(), russh::Error>>) -> Result<(), ConnectError> {
    request.await.map_err(|e| ssh_error(&e))
}

struct Reader {
    channel: ChannelReadHalf,
    /// Output that came before the server agreed to the shell.
    early: Vec<u8>,
    /// How the shell ended, once the server told it.
    status: Option<Option<u32>>,
    ending: Ending,
}

impl Reader {
    /// Waits for the answer to the last request.
    async fn agreed(&mut self, otherwise: &str) -> Result<(), ConnectError> {
        loop {
            match self.channel.wait().await {
                Some(ChannelMsg::Success) => return Ok(()),
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    self.early.extend_from_slice(&data);
                }
                Some(ChannelMsg::Failure | ChannelMsg::Close) => return Err(no_shell(otherwise)),
                Some(_) => {}
                None => return Err(self.lost().unwrap_or_else(|| no_shell(otherwise))),
            }
        }
    }

    fn lost(&self) -> Option<ConnectError> {
        self.ending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl ShellReader for Reader {
    async fn read(&mut self) -> Output {
        if !self.early.is_empty() {
            return Output::Data(std::mem::take(&mut self.early));
        }
        loop {
            match self.channel.wait().await {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    return Output::Data(data.into());
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    self.status = Some(Some(exit_status));
                }
                Some(ChannelMsg::ExitSignal { .. }) => self.status = Some(None),
                Some(ChannelMsg::Close) => {
                    let status = self.status.flatten();
                    return Output::Ended(Ended::Exited { status });
                }
                Some(_) => {}
                None => {
                    // Without a goodbye of the shell the connection is gone.
                    let ended = match (self.status, self.lost()) {
                        (Some(status), _) => Ended::Exited { status },
                        (None, Some(error)) => Ended::Lost { error },
                        (None, None) => Ended::Exited { status: None },
                    };
                    return Output::Ended(ended);
                }
            }
        }
    }
}

struct Writer {
    channel: ChannelWriteHalf<Msg>,
}

#[async_trait]
impl ShellWriter for Writer {
    async fn write(&mut self, data: Vec<u8>) -> Result<(), ConnectError> {
        sent(self.channel.data_bytes(data)).await
    }

    async fn resize(&mut self, size: Size) -> Result<(), ConnectError> {
        sent(self.channel.window_change(size.cols, size.rows, 0, 0)).await
    }
}
