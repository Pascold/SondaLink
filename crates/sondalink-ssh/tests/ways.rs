//! Jump hosts and tunnels, with servers in this process that lead on.

mod common;

use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use common::{host_key, key, Desk};
use russh::server::{Auth as Reply, ChannelOpenHandle, Msg, Session as Served};
use russh::{Channel, ChannelOpenFailure};
use sondalink_core::connect::{Answer, ErrorKind, JumpHost, Question, Typed};
use sondalink_core::known_hosts::KnownHosts;
use sondalink_core::secrets::{MemoryStore, SecretStore as _};
use sondalink_core::session::{Session, Tunnel, TunnelKind};
use sondalink_core::worker::{Event, RequestId, Target, Worker};
use sondalink_ssh::Ssh;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A server that leads on to others. Its password is its name.
#[derive(Clone)]
struct Gate {
    password: &'static str,
    /// Where it was asked to go.
    asked: Arc<Mutex<Vec<(String, u32)>>>,
    /// The ports it was asked to give back.
    given_back: Arc<Mutex<Vec<u32>>>,
}

impl russh::server::Handler for Gate {
    type Error = russh::Error;

    async fn auth_password(&mut self, _user: &str, password: &str) -> Result<Reply, Self::Error> {
        Ok(match password == self.password {
            true => Reply::Accept,
            false => Reply::reject(),
        })
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _from: &str,
        _from_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Served,
    ) -> Result<(), Self::Error> {
        self.asked.lock().unwrap().push((host.to_owned(), port));
        // A name only this server knows.
        let host = match host {
            "inside" => "127.0.0.1".to_owned(),
            host => host.to_owned(),
        };
        let place = (host, u16::try_from(port).unwrap());
        tokio::spawn(async move {
            match TcpStream::connect(place).await {
                Ok(mut there) => {
                    reply.accept().await;
                    let mut here = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut here, &mut there).await;
                }
                Err(_) => reply.reject(ChannelOpenFailure::ConnectFailed).await,
            }
        });
        Ok(())
    }

    async fn tcpip_forward(
        &mut self,
        address: &str,
        port: &mut u32,
        session: &mut Served,
    ) -> Result<bool, Self::Error> {
        let place = (address.to_owned(), u16::try_from(*port).unwrap());
        let Ok(listener) = TcpListener::bind(place).await else {
            return Ok(false);
        };
        let (handle, address, port) = (session.handle(), address.to_owned(), *port);
        tokio::spawn(async move {
            while let Ok((mut here, _)) = listener.accept().await {
                let opened =
                    handle.channel_open_forwarded_tcpip(address.clone(), port, "127.0.0.1", 1);
                let Ok(channel) = opened.await else { continue };
                tokio::spawn(async move {
                    let mut there = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut here, &mut there).await;
                });
            }
        });
        Ok(true)
    }

    async fn cancel_tcpip_forward(
        &mut self,
        _address: &str,
        port: u32,
        _session: &mut Served,
    ) -> Result<bool, Self::Error> {
        self.given_back.lock().unwrap().push(port);
        Ok(true)
    }
}

/// Starts a server that shows key `seed`.
async fn serve(password: &'static str, seed: u8) -> (u16, Gate) {
    let mut config = russh::server::Config::default();
    config.keys = vec![key(seed)];
    config.auth_rejection_time = Duration::from_millis(5);
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let gate = Gate {
        password,
        asked: Arc::default(),
        given_back: Arc::default(),
    };
    let server = gate.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            // As OpenSSH, it takes what comes also while it cannot send. The
            // library alone would not, and two who only send wait forever.
            let (stream, mut buffered) = tokio::io::duplex(16 << 20);
            tokio::spawn(async move {
                let _ = tokio::io::copy_bidirectional(&mut socket, &mut buffered).await;
            });
            let (config, server) = (config.clone(), server.clone());
            tokio::spawn(async move {
                if let Ok(session) = russh::server::run_stream(config, stream, server).await {
                    let _ = session.await;
                }
            });
        }
    });
    (port, gate)
}

/// Repeats what it hears, once the other side is done.
async fn echo() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut heard = Vec::new();
                let _ = stream.read_to_end(&mut heard).await;
                let _ = stream.write_all(&heard).await;
            });
        }
    });
    port
}

fn session(id: &str, host: &str, port: u16) -> Session {
    Session {
        id: id.into(),
        name: format!("the {id}"),
        host: host.into(),
        port,
        user: "me".into(),
        ..Session::default()
    }
}

#[tokio::test]
async fn a_jump_host_has_its_own_key_and_password() {
    let (far_port, far) = serve("far", 1).await;
    let (jump_port, jump) = serve("jump", 2).await;
    let desk = Desk::new();
    let target = session("target", "inside", far_port);
    let through = session("jump", "127.0.0.1", jump_port);
    // The key and the password of the jump host, then those of the server.
    desk.will_answer(&[], false);
    desk.will_answer(&["jump"], true);
    desk.will_answer(&[], false);
    desk.will_answer(&["far"], true);
    let login = desk.login_over(target.clone(), Some(through.clone()));
    let login = login.await.unwrap();
    assert_eq!(login.link.server().host_key, Some(host_key(1)));
    login.link.close().await;
    let asked = desk.asked();
    assert!(
        matches!(&asked[..], [
            Question::HostKey { host: a, key: first, .. },
            Question::Password { host: b, .. },
            Question::HostKey { host: c, key: second, .. },
            Question::Password { host: d, .. },
        ] if (&**a, &**b, &**c, &**d) == ("127.0.0.1", "127.0.0.1", "inside", "inside")
            && (first, second) == (&host_key(2), &host_key(1))),
        "{asked:?}"
    );
    assert_eq!(desk.store.get("jump").unwrap(), Some("jump".into()));
    assert_eq!(desk.store.get("target").unwrap(), Some("far".into()));
    // Once for its key, and once more after it was trusted.
    let place = ("inside".to_owned(), u32::from(far_port));
    assert_eq!(*jump.asked.lock().unwrap(), [place.clone(), place]);
    assert!(far.asked.lock().unwrap().is_empty());

    // Another key of the jump host is as bad as one of the server, and
    // the error tells whose it is.
    let mut hosts = KnownHosts::load(&desk.known_hosts()).unwrap();
    hosts.trust("127.0.0.1", jump_port, host_key(9));
    hosts.save(&desk.known_hosts()).unwrap();
    let error = desk.login_over(target, Some(through)).await.err().unwrap();
    assert!(matches!(error.kind, ErrorKind::HostKeyChanged { .. }));
    let host = JumpHost {
        name: "the jump".into(),
        host: "127.0.0.1".into(),
        port: jump_port,
    };
    assert_eq!(error.jump.as_deref(), Some(&host));
    assert!(desk.asked().is_empty());
}

#[tokio::test]
async fn a_jump_host_that_gets_nowhere_is_told_from_the_server() {
    let (jump_port, _) = serve("jump", 2).await;
    let unused = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        listener.local_addr().unwrap().port()
    };
    let desk = Desk::new();
    desk.trust(jump_port, 2);
    desk.will_answer(&["jump"], false);
    let login = desk.login_over(
        session("target", "inside", unused),
        Some(session("jump", "127.0.0.1", jump_port)),
    );
    let error = login.await.err().unwrap();
    assert_eq!((error.kind, error.jump), (ErrorKind::JumpRefused, None));
}

/// The worker of a user who trusts the servers and knows passwords.
struct Window {
    _desk: Desk,
    worker: Worker,
    events: mpsc::Receiver<Event>,
}

const SOON: Duration = Duration::from_secs(20);

impl Window {
    fn new(servers: &[(&str, u16, u8)]) -> Self {
        let desk = Desk::new();
        let mut hosts = KnownHosts::default();
        for (host, port, seed) in servers {
            hosts.trust(host, *port, host_key(*seed));
        }
        hosts.save(&desk.known_hosts()).unwrap();
        let (sender, events) = mpsc::channel();
        let store = Arc::new(MemoryStore::default());
        let listener = move |event| {
            let _ = sender.send(event);
        };
        let worker =
            Worker::start(Arc::new(Ssh), store, Some(desk.known_hosts()), listener).unwrap();
        Self {
            _desk: desk,
            worker,
            events,
        }
    }

    /// The next event that matters; blocks, so not for the test's thread.
    fn next(&self) -> Event {
        tokio::task::block_in_place(|| loop {
            match self.events.recv_timeout(SOON).unwrap() {
                Event::Step { .. } => {}
                event => return event,
            }
        })
    }

    /// Answers the next question with `password`; returns the name of the
    /// jump host that asked.
    fn give(&self, password: &str) -> Option<String> {
        let Event::Asked { id, jump, .. } = self.next() else {
            panic!("no question");
        };
        let answer = Answer {
            values: vec![password.into()],
            remember: false,
        };
        self.worker.answer(id, Some(answer));
        jump.map(|jump| jump.name)
    }

    /// The news of other tunnels may come in between.
    fn connected(&self, wanted: RequestId) {
        let event = loop {
            match self.next() {
                Event::Tunnel { .. } => {}
                event => break event,
            }
        };
        assert!(
            matches!(event, Event::Connected { request, result: Ok(_) } if request == wanted),
            "{event:?}"
        );
    }

    /// The next tunnel event that `what` is true for.
    fn until(&self, what: impl Fn(usize, Option<&ErrorKind>) -> bool) {
        loop {
            match self.next() {
                Event::Tunnel { open, trouble, .. } => {
                    if what(open, trouble.as_ref().map(|t| &t.kind)) {
                        return;
                    }
                }
                event => panic!("{event:?}"),
            }
        }
    }
}

fn target(session: &Session) -> Target {
    Target {
        session: session.clone(),
        typed: Typed::default(),
        can_remember: false,
    }
}

async fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

fn tunnel(kind: TunnelKind, port: u16, host_port: u16) -> Tunnel {
    Tunnel {
        kind,
        port,
        host: "inside".into(),
        host_port,
        ..Tunnel::default()
    }
}

/// Sends a megabyte through `stream`, says that this was all, and expects
/// it back.
async fn there_and_back(mut stream: TcpStream) {
    let data: Vec<u8> = (0..1_000_000_u32).flat_map(u32::to_le_bytes).collect();
    let (mut reader, mut writer) = stream.split();
    let send = async {
        writer.write_all(&data).await.unwrap();
        writer.shutdown().await.unwrap();
    };
    let mut back = Vec::new();
    let work = async { tokio::join!(send, reader.read_to_end(&mut back)) };
    let (_, read) = tokio::time::timeout(SOON, work).await.unwrap();
    read.unwrap();
    assert!(back == data, "{} bytes came back", back.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn jump_hosts_can_be_chained_and_are_asked_once_each() {
    let (far_port, _) = serve("far", 1).await;
    let (middle_port, _) = serve("middle", 2).await;
    let (near_port, _) = serve("near", 3).await;
    let window = Window::new(&[
        ("inside", far_port, 1),
        ("inside", middle_port, 2),
        ("127.0.0.1", near_port, 3),
    ]);
    let near = session("near", "127.0.0.1", near_port);
    let mut middle = session("middle", "inside", middle_port);
    middle.jump = "near".into();
    let mut far = session("far", "inside", far_port);
    far.jump = "middle".into();
    window.worker.sync_sessions(&[near.clone(), middle.clone()]);
    window.worker.test(1, target(&far));
    assert_eq!(window.give("near").as_deref(), Some("the near"));
    assert_eq!(window.give("middle").as_deref(), Some("the middle"));
    assert_eq!(window.give("far"), None);
    window.connected(1);

    // What was typed for each goes to that one only: all are let in.
    let mut typed = Typed::new(&near, "near".into());
    typed.set(&middle, Some("middle".into()));
    typed.set(&far, Some("far".into()));
    let again = Target {
        typed: typed.clone(),
        ..target(&far)
    };
    window.worker.test(2, again.clone());
    window.connected(2);

    // A jump host that is gone, or leads in circles, is never skipped.
    let failed = |sessions: &[Session]| {
        window.worker.sync_sessions(sessions);
        window.worker.test(3, again.clone());
        match window.next() {
            Event::Connected {
                result: Err(error), ..
            } => error.kind,
            event => panic!("{event:?}"),
        }
    };
    assert_eq!(failed(std::slice::from_ref(&near)), ErrorKind::JumpMissing);
    assert_eq!(failed(&[middle.clone()]), ErrorKind::JumpMissing);
    let mut circle = near;
    circle.jump = "middle".into();
    assert_eq!(failed(&[circle, middle]), ErrorKind::JumpLoop);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_tunnel_leads_to_what_the_server_reaches() {
    let (port, gate) = serve("pw", 1).await;
    let window = Window::new(&[("127.0.0.1", port, 1)]);
    let server = session("s", "127.0.0.1", port);
    let (here, there) = (free_port().await, echo().await);
    let local = tunnel(TunnelKind::Local, here, there);
    window.worker.open_tunnel(1, target(&server), local.clone());
    window.give("pw");
    window.connected(1);
    assert_eq!(window.worker.open_tunnels(), 1);
    let connect = || async { TcpStream::connect(("127.0.0.1", here)).await.unwrap() };
    let (one, two) = (connect().await, connect().await);
    tokio::join!(there_and_back(one), there_and_back(two));
    window.until(|open, trouble| open == 0 && trouble.is_none());
    assert_eq!(gate.asked.lock().unwrap()[0].0, "inside");

    // The port is taken now, and the connection serves the next one too.
    window.worker.open_tunnel(2, target(&server), local);
    let Event::Connected {
        result: Err(error), ..
    } = window.next()
    else {
        panic!("two listen on one port");
    };
    assert_eq!(error.kind, ErrorKind::PortTaken);

    // A place the server does not get to closes the connection, and the
    // tunnel goes on.
    let nowhere = free_port().await;
    let other = free_port().await;
    let broken = tunnel(TunnelKind::Local, other, nowhere);
    window.worker.open_tunnel(3, target(&server), broken);
    window.connected(3);
    let mut stream = TcpStream::connect(("127.0.0.1", other)).await.unwrap();
    assert_eq!(stream.read(&mut [0; 8]).await.unwrap_or(0), 0);
    window.until(|open, trouble| open == 0 && trouble == Some(&ErrorKind::DialRefused));

    // Stopped, it listens no more.
    window.worker.cancel(1);
    for _ in 0..100 {
        if TcpStream::connect(("127.0.0.1", here)).await.is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the port is still open");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_tunnel_leads_back_here() {
    let (port, gate) = serve("pw", 1).await;
    let window = Window::new(&[("127.0.0.1", port, 1)]);
    let server = session("s", "127.0.0.1", port);
    let (there, here) = (free_port().await, echo().await);
    let remote = Tunnel {
        host: "127.0.0.1".into(),
        ..tunnel(TunnelKind::Remote, there, here)
    };
    window
        .worker
        .open_tunnel(1, target(&server), remote.clone());
    window.give("pw");
    window.connected(1);
    there_and_back(TcpStream::connect(("127.0.0.1", there)).await.unwrap()).await;

    // Stopped, the port goes back before anyone asks for it again. This
    // server never closes it, so it refuses then. Another tunnel keeps the
    // connection.
    let socks = tunnel(TunnelKind::Socks, free_port().await, 0);
    window.worker.open_tunnel(2, target(&server), socks);
    window.connected(2);
    window.worker.cancel(1);
    window.worker.open_tunnel(3, target(&server), remote);
    let error = loop {
        if let Event::Connected { result, .. } = window.next() {
            break result.unwrap_err();
        }
    };
    assert_eq!(error.kind, ErrorKind::ListenRefused);
    assert_eq!(*gate.given_back.lock().unwrap(), [u32::from(there)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_socks_tunnel_goes_where_programs_want() {
    let (port, gate) = serve("pw", 1).await;
    let window = Window::new(&[("127.0.0.1", port, 1)]);
    let server = session("s", "127.0.0.1", port);
    let (here, there) = (free_port().await, echo().await);
    let socks = tunnel(TunnelKind::Socks, here, 0);
    window.worker.open_tunnel(1, target(&server), socks);
    window.give("pw");
    window.connected(1);
    let ask = |port: u16| async move {
        let mut stream = TcpStream::connect(("127.0.0.1", here)).await.unwrap();
        stream.write_all(b"\x05\x01\x00").await.unwrap();
        stream.read_exact(&mut [0; 2]).await.unwrap();
        stream
            .write_all(b"\x05\x01\x00\x03\x06inside")
            .await
            .unwrap();
        stream.write_all(&port.to_be_bytes()).await.unwrap();
        let mut reply = [0; 10];
        stream.read_exact(&mut reply).await.unwrap();
        (stream, reply[1])
    };
    let (stream, reply) = ask(there).await;
    assert_eq!(reply, 0);
    there_and_back(stream).await;
    assert_eq!(gate.asked.lock().unwrap()[0].0, "inside");
    let (_, reply) = ask(free_port().await).await;
    assert_ne!(reply, 0);
}
