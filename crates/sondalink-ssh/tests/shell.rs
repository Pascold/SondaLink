//! Terminals on an SSH server in this process.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{key, Desk};
use russh::server::{Auth as Reply, ChannelOpenHandle, Msg, Session as Served};
use russh::{Channel, ChannelId, Pty};
use sondalink_core::connect::{ErrorKind, Login};
use sondalink_core::session::Session;
use sondalink_core::terminal::{Ended, Output, Shell, Size};
use tokio::net::TcpListener;

/// Lets everyone in. The shell repeats what it gets; some words do more.
struct Server {
    has_shell: bool,
}

impl russh::server::Handler for Server {
    type Error = russh::Error;

    async fn auth_none(&mut self, _user: &str) -> Result<Reply, Self::Error> {
        Ok(Reply::Accept)
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Served,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        term: &str,
        cols: u32,
        rows: u32,
        _width: u32,
        _height: u32,
        modes: &[(Pty, u32)],
        session: &mut Served,
    ) -> Result<(), Self::Error> {
        assert!(modes.contains(&(Pty::IUTF8, 1)));
        session.channel_success(channel)?;
        // Before the shell was even asked for.
        session.data(channel, format!("{term} {cols}x{rows}\n"))
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Served,
    ) -> Result<(), Self::Error> {
        if self.has_shell {
            session.channel_success(channel)
        } else {
            session.channel_failure(channel)
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn window_change_request(
        &mut self,
        channel: ChannelId,
        cols: u32,
        rows: u32,
        _width: u32,
        _height: u32,
        session: &mut Served,
    ) -> Result<(), Self::Error> {
        session.data(channel, format!("{cols}x{rows}\n"))
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Served,
    ) -> Result<(), Self::Error> {
        match data {
            b"flood" => session.data(channel, vec![b'y'; 8 << 20]),
            b"exit" => {
                session.exit_status_request(channel, 7)?;
                session.close(channel)
            }
            b"drop" => Err(russh::Error::Disconnect),
            data => session.data(channel, data.to_vec()),
        }
    }
}

async fn login(has_shell: bool) -> Login {
    let mut config = russh::server::Config::default();
    config.keys = vec![key(1)];
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        if let Ok(session) = russh::server::run_stream(config, socket, Server { has_shell }).await {
            let _ = session.await;
        }
    });
    let desk = Desk::new();
    desk.trust(port, 1);
    desk.login(Session {
        host: "127.0.0.1".into(),
        port,
        user: "me".into(),
        ..Session::default()
    })
    .await
    .unwrap()
}

const SIZE: Size = Size { cols: 80, rows: 24 };

async fn read(shell: &mut Shell) -> Output {
    tokio::time::timeout(Duration::from_secs(10), shell.reader.read())
        .await
        .expect("no output")
}

/// Reads until `text` came.
async fn expect(shell: &mut Shell, text: &str) {
    let mut all = Vec::new();
    while !String::from_utf8_lossy(&all).contains(text) {
        match read(shell).await {
            Output::Data(data) => all.extend(data),
            Output::Ended(ended) => panic!("{ended:?} after {}", String::from_utf8_lossy(&all)),
        }
    }
}

#[tokio::test]
async fn a_shell_from_start_to_end() {
    let login = login(true).await;
    let mut shell = login.link.shell(SIZE).await.unwrap();
    expect(&mut shell, "xterm-256color 80x24\n").await;
    shell.writer.write("zażółć".into()).await.unwrap();
    expect(&mut shell, "zażółć").await;
    shell
        .writer
        .resize(Size {
            cols: 100,
            rows: 30,
        })
        .await
        .unwrap();
    expect(&mut shell, "100x30\n").await;
    shell.writer.write(b"exit".to_vec()).await.unwrap();
    let ended = Ended::Exited { status: Some(7) };
    assert_eq!(read(&mut shell).await, Output::Ended(ended));
}

#[tokio::test]
async fn a_shell_nobody_reads_does_not_stop_another() {
    let login = login(true).await;
    let mut stuck = login.link.shell(SIZE).await.unwrap();
    stuck.writer.write(b"flood".to_vec()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut shell = login.link.shell(SIZE).await.unwrap();
    shell.writer.write(b"hello".to_vec()).await.unwrap();
    expect(&mut shell, "hello").await;
}

#[tokio::test]
async fn a_lost_connection_is_told_apart_from_an_exit() {
    let login = login(true).await;
    let mut shell = login.link.shell(SIZE).await.unwrap();
    let mut other = login.link.shell(SIZE).await.unwrap();
    shell.writer.write(b"drop".to_vec()).await.unwrap();
    for shell in [&mut shell, &mut other] {
        expect(shell, "80x24\n").await;
        let output = read(shell).await;
        assert!(
            matches!(output, Output::Ended(Ended::Lost { .. })),
            "{output:?}"
        );
    }
    assert!(login.link.shell(SIZE).await.is_err());
}

#[tokio::test]
async fn a_server_without_a_shell_says_so() {
    let login = login(false).await;
    let error = login.link.shell(SIZE).await.err().unwrap();
    assert_eq!(error.kind, ErrorKind::NoShell);
}
