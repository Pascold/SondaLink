//! Logins to a real OpenSSH server, see `tests/docker-compose.yml`:
//!
//! ```sh
//! docker compose -f tests/docker-compose.yml up -d --build
//! cargo test -p sondalink-ssh --test openssh -- --ignored
//! ```

mod common;

use common::{key, Desk};
use russh::keys::ssh_key::LineEnding;
use sondalink_core::connect::{ErrorKind, Question};
use sondalink_core::session::{Auth, Session};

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
