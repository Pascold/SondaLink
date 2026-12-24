//! Logins to a real OpenSSH server, see `tests/docker-compose.yml`:
//!
//! ```sh
//! docker compose -f tests/docker-compose.yml up -d --build
//! cargo test -p sondalink-ssh --test openssh -- --ignored
//! ```

mod common;

use std::time::Duration;

use common::{key, Desk};
use russh::keys::ssh_key::LineEnding;
use sondalink_core::connect::{ErrorKind, Question};
use sondalink_core::session::{Auth, Session};
use sondalink_core::terminal::{Ended, Output, ShellReader, Size};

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
