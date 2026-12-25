//! Logins to a real OpenSSH server, see `tests/docker-compose.yml`:
//!
//! ```sh
//! docker compose -f tests/docker-compose.yml up -d --build
//! cargo test -p sondalink-ssh --test openssh -- --ignored
//! ```

mod common;

use std::sync::{mpsc, Arc};
use std::time::Duration;

use common::{key, Desk};
use russh::keys::ssh_key::LineEnding;
use sondalink_core::connect::{Answer, ErrorKind, Question, Typed};
use sondalink_core::files::name::escape;
use sondalink_core::files::tree::{self, Job};
use sondalink_core::files::{create, open, rename, FileErrorKind, Kind, New};
use sondalink_core::secrets::MemoryStore;
use sondalink_core::session::{Auth, Session, Tunnel, TunnelKind};
use sondalink_core::terminal::{Ended, Output, ShellReader, Size};
use sondalink_core::worker::{Event, RequestId, Target, Worker};
use sondalink_ssh::Ssh;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn session(port: u16, auth: Auth) -> Session {
    Session {
        id: "s".into(),
        host: "127.0.0.1".into(),
        port,
        user: "me".into(),
        auth,
        ..Session::default()
    }
}

/// The key `tests/openssh/authorized_keys` has.
#[test]
fn the_server_knows_the_key_of_the_tests() {
    let known = include_str!("../../../tests/openssh/authorized_keys");
    assert_eq!(known.trim(), key(2).public_key().to_openssh().unwrap());
}

#[tokio::test]
#[ignore = "needs tests/docker-compose.yml"]
async fn password() {
    let desk = Desk::new();
    desk.will_answer(&[], false);
    desk.will_answer(&["wrong"], true);
    desk.will_answer(&["pw"], true);
    let tested = desk.test(session(2201, Auth::Password)).await.unwrap();
    assert!(tested.server.software.starts_with("OpenSSH"), "{tested:?}");
    assert!(tested.remembered);
}

#[tokio::test]
#[ignore = "needs tests/docker-compose.yml"]
async fn password_as_a_question() {
    let desk = Desk::new();
    desk.will_answer(&[], false);
    desk.will_answer(&["wrong"], true);
    desk.will_answer(&["pw"], true);
    let tested = desk.test(session(2202, Auth::Password)).await.unwrap();
    assert!(tested.remembered);
    assert!(matches!(
        &desk.asked()[1..],
        [
            Question::Password { again: false, .. },
            Question::Password { again: true, .. }
        ]
    ));
}

#[tokio::test]
#[ignore = "needs tests/docker-compose.yml"]
async fn key_and_question() {
    let desk = Desk::new();
    let file = desk.write_key(&key(2).to_openssh(LineEnding::LF).unwrap());
    let session = Session {
        key_file: file,
        ..session(2203, Auth::Key)
    };
    desk.will_answer(&[], false);
    desk.will_answer(&["pw"], false);
    desk.test(session).await.unwrap();
    assert!(matches!(
        &desk.asked()[..],
        [Question::HostKey { .. }, Question::Interactive { .. }]
    ));
}

#[tokio::test]
#[ignore = "needs tests/docker-compose.yml"]
async fn wrong_passwords() {
    let desk = Desk::new();
    desk.will_answer(&[], false);
    for _ in 0..3 {
        desk.will_answer(&["wrong"], true);
    }
    let error = desk.test(session(2201, Auth::Password)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::LoginRefused);
}

/// Reads until `text` came; returns everything.
async fn until(reader: &mut dyn ShellReader, text: &str) -> String {
    let mut all = Vec::new();
    let read = async {
        loop {
            match reader.read().await {
                Output::Data(data) => all.extend(data),
                Output::Ended(ended) => panic!("ended: {ended:?}"),
            }
            if String::from_utf8_lossy(&all).contains(text) {
                return;
            }
        }
    };
    let result = tokio::time::timeout(Duration::from_secs(10), read).await;
    let all = String::from_utf8_lossy(&all).into_owned();
    assert!(result.is_ok(), "no {text:?} in {all:?}");
    all
}

#[tokio::test]
#[ignore = "needs tests/docker-compose.yml"]
async fn a_terminal() {
    let desk = Desk::new();
    desk.will_answer(&[], false);
    desk.will_answer(&["pw"], false);
    let login = desk.login(session(2201, Auth::Password)).await.unwrap();
    let size = Size { cols: 91, rows: 33 };
    let mut shell = login.link.shell(size).await.unwrap();
    let (reader, writer) = (&mut *shell.reader, &mut *shell.writer);
    writer
        .write(b"stty size; echo $TERM; stty -a | grep -o iutf8; echo a''b\n".to_vec())
        .await
        .unwrap();
    let told = until(reader, "ab\r\n").await;
    assert!(told.contains("33 91\r\n"), "{told}");
    assert!(told.contains("xterm-256color\r\n"), "{told}");
    assert!(told.contains("\niutf8\r\n"), "{told}");
    writer.resize(Size { cols: 70, rows: 20 }).await.unwrap();
    writer
        .write("stty size; echo 'zażółć 🦀' | tr a b\n".into())
        .await
        .unwrap();
    let told = until(reader, "zbżółć 🦀").await;
    assert!(told.contains("20 70\r\n"), "{told}");

    // Output without an end nobody reads, and another shell meanwhile.
    writer.write(b"yes\n".to_vec()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut other = login.link.shell(size).await.unwrap();
    other.writer.write(b"echo c''d\n".to_vec()).await.unwrap();
    until(&mut *other.reader, "cd\r\n").await;
    // Ctrl+C gets through all the same.
    writer.write(vec![3]).await.unwrap();
    writer.write(b"echo e''f; exit 7\n".to_vec()).await.unwrap();
    until(reader, "ef\r\n").await;
    let ended = loop {
        if let Output::Ended(ended) = reader.read().await {
            break ended;
        }
    };
    assert_eq!(ended, Ended::Exited { status: Some(7) });
    login.link.close().await;
}

#[tokio::test]
#[ignore = "needs tests/docker-compose.yml"]
async fn files() {
    let desk = Desk::new();
    desk.will_answer(&[], false);
    desk.will_answer(&["pw"], false);
    let login = desk.login(session(2201, Auth::Password)).await.unwrap();
    let fs = login.link.files().await.unwrap();
    let home = open(&*fs, "/", "").await.unwrap();
    assert_eq!(home.path, "/home/me");

    // A folder of its own, whatever an earlier run left.
    let folder = "sondalink-test";
    if home.entries.iter().any(|e| e.name == folder) {
        let left = vec![format!("/home/me/{folder}")];
        tree::delete(&*fs, left, &Job::default()).await;
    }
    create(&*fs, "/home/me", folder, &New::Folder)
        .await
        .unwrap();
    let folder = format!("/home/me/{folder}");
    let odd = escape(b"za\xbf\xf3\xb3\xe6");
    for name in ["a", &odd] {
        create(&*fs, &folder, name, &New::File).await.unwrap();
    }
    create(&*fs, &folder, "sub", &New::Folder).await.unwrap();
    let link = |target: &str| New::Link {
        target: target.into(),
    };
    for (name, target) in [("etc", "/etc"), ("up", ".."), ("nowhere", "gone")] {
        create(&*fs, &folder, name, &link(target)).await.unwrap();
    }
    assert_eq!(
        fs.read_link(&format!("{folder}/etc")).await.unwrap(),
        "/etc"
    );

    let error = rename(&*fs, &folder, "a", "sub").await.unwrap_err();
    assert_eq!(error.kind, FileErrorKind::Exists);
    let odder = format!("{odd}.txt");
    rename(&*fs, &folder, &odd, &odder).await.unwrap();
    fs.set_mode(&format!("{folder}/a"), 0o4750).await.unwrap();

    let mut entries = open(&*fs, &folder, ".").await.unwrap().entries;
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let seen: Vec<_> = entries
        .iter()
        .map(|e| (&*e.name, e.meta.kind, e.to_folder))
        .collect();
    let expected = [
        ("a", Kind::File, false),
        ("etc", Kind::Link, true),
        ("nowhere", Kind::Link, false),
        ("sub", Kind::Folder, false),
        ("up", Kind::Link, true),
        (&*odder, Kind::File, false),
    ];
    assert_eq!(seen, expected);
    assert_eq!(entries[0].meta.mode, Some(0o4750));

    for (path, kind) in [
        ("/root", FileErrorKind::Denied),
        ("/etc/passwd", FileErrorKind::NotAFolder),
        ("/gone", FileErrorKind::NotFound),
    ] {
        let error = open(&*fs, "/", path).await.unwrap_err();
        assert_eq!(error.kind, kind, "{path}: {error}");
    }
    let error = fs.remove_folder(&folder).await.unwrap_err();
    assert_eq!(error.kind, FileErrorKind::NotEmpty);

    let job = Job::default();
    tree::delete(&*fs, vec![folder], &job).await;
    let report = job.report();
    assert_eq!(report.failures, []);
    assert_eq!((report.done.files, report.done.folders), (5, 2));
    // What the links led to is still there.
    assert!(open(&*fs, "/etc", ".").await.unwrap().entries.len() > 5);
}

/// Opens a tunnel and answers every question; panics if it does not open.
fn open_tunnel(
    worker: &Worker,
    events: &mpsc::Receiver<Event>,
    request: RequestId,
    session: &Session,
    tunnel: Tunnel,
) -> usize {
    let target = Target {
        session: session.clone(),
        typed: Typed::default(),
        can_remember: false,
    };
    worker.open_tunnel(request, target, tunnel);
    let mut asked = 0;
    loop {
        match events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::Asked { id, question, .. } => {
                asked += 1;
                let values = match question {
                    Question::HostKey { .. } => vec![],
                    _ => vec!["pw".into()],
                };
                let answer = Answer {
                    values,
                    remember: false,
                };
                worker.answer(id, Some(answer));
            }
            Event::Connected { result, .. } => {
                result.unwrap();
                return asked;
            }
            _ => {}
        }
    }
}

async fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

/// Through one port of the server to another, and there and back again:
/// a local tunnel leads to the end of a remote one, which leads here.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs tests/docker-compose.yml"]
async fn tunnels_through_a_jump_host() {
    let dir = tempfile::tempdir().unwrap();
    let (sender, events) = mpsc::channel();
    let worker = Worker::start(
        Arc::new(Ssh),
        Arc::new(MemoryStore::default()),
        Some(dir.path().join("known_hosts.toml")),
        move |event| {
            let _ = sender.send(event);
        },
    )
    .unwrap();
    let jump = Session {
        id: "jump".into(),
        ..session(2201, Auth::Password)
    };
    let server = Session {
        jump: "jump".into(),
        ..session(2202, Auth::Password)
    };
    worker.sync_sessions(&[jump, server.clone()]);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut read, mut write) = stream.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
                let _ = write.shutdown().await;
            });
        }
    });
    let tunnel = |kind, port, host_port| Tunnel {
        kind,
        port,
        host: "127.0.0.1".into(),
        host_port,
        ..Tunnel::default()
    };
    let remote = tunnel(TunnelKind::Remote, 34_567, home);
    let asked = open_tunnel(&worker, &events, 1, &server, remote.clone());
    assert_eq!(asked, 4, "a key and a password for each of the two");
    let here = free_port().await;
    let local = tunnel(TunnelKind::Local, here, 34_567);
    // The connection is there already.
    assert_eq!(open_tunnel(&worker, &events, 2, &server, local), 0);

    let bytes: Vec<u8> = (0..3_000_000_u32).map(|n| (n % 251) as u8).collect();
    let there_and_back = |mut stream: TcpStream| {
        let bytes = bytes.clone();
        async move {
            let (mut read, mut write) = stream.split();
            let mut back = Vec::new();
            let send = async {
                write.write_all(&bytes).await.unwrap();
                write.shutdown().await.unwrap();
            };
            let (_, read) = tokio::join!(send, read.read_to_end(&mut back));
            read.unwrap();
            assert!(back == bytes, "{} bytes came back", back.len());
        }
    };
    let connect = || TcpStream::connect(("127.0.0.1", here));
    let (one, two) = (connect().await.unwrap(), connect().await.unwrap());
    tokio::join!(there_and_back(one), there_and_back(two));

    let here = free_port().await;
    let socks = tunnel(TunnelKind::Socks, here, 0);
    open_tunnel(&worker, &events, 3, &server, socks);
    let mut stream = TcpStream::connect(("127.0.0.1", here)).await.unwrap();
    stream.write_all(b"\x05\x01\x00").await.unwrap();
    stream.read_exact(&mut [0; 2]).await.unwrap();
    let ask = b"\x05\x01\x00\x03\x09localhost\x87\x07";
    stream.write_all(ask).await.unwrap();
    let mut reply = [0; 10];
    stream.read_exact(&mut reply).await.unwrap();
    assert_eq!(reply[1], 0, "34567 of the server: {reply:?}");
    there_and_back(stream).await;

    // The server frees the port once the tunnel is stopped.
    worker.cancel(1);
    open_tunnel(&worker, &events, 4, &server, remote);
}
