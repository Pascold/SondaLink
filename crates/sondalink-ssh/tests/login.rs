//! Logins to an SSH server in this process, as a user goes through them.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{host_key, key, Desk};
use russh::keys::ssh_key::LineEnding;
use russh::server::{Auth as Reply, Response, VerifiedPublicKey};
use russh::{MethodKind, MethodSet};
use sondalink_core::connect::{ErrorKind, Question};
use sondalink_core::known_hosts::KnownHosts;
use sondalink_core::secrets::SecretStore;
use sondalink_core::session::{Auth, Session};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// How the server lets `me` in, with the password `pw`, the key 2 and the
/// code `123`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Policy {
    Password,
    /// The password, asked for as a question.
    PasswordQuestion,
    /// The password as a question, then a code.
    PasswordAndCode,
    /// The key, then a code.
    KeyAndCode,
    /// The key, then the password.
    KeyAndPassword,
    /// Closes the connection at the first password.
    Closes,
}

#[derive(Clone)]
struct Server {
    policy: Policy,
    key_accepted: bool,
    questions: usize,
    /// Everything that was sent as a password.
    passwords: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn methods(&self) -> MethodSet {
        let methods: &[MethodKind] = match self.policy {
            Policy::Password | Policy::Closes => &[MethodKind::Password],
            Policy::PasswordQuestion | Policy::PasswordAndCode => {
                &[MethodKind::KeyboardInteractive]
            }
            Policy::KeyAndCode if self.key_accepted => &[MethodKind::KeyboardInteractive],
            Policy::KeyAndPassword if self.key_accepted => &[MethodKind::Password],
            Policy::KeyAndCode | Policy::KeyAndPassword => &[MethodKind::PublicKey],
        };
        methods.into()
    }

    fn no(&self, partial_success: bool) -> Reply {
        Reply::Reject {
            proceed_with_methods: Some(self.methods()),
            partial_success,
        }
    }

    fn ask(text: &'static str) -> Reply {
        Reply::Partial {
            name: "".into(),
            instructions: "".into(),
            prompts: vec![(text.into(), false)].into(),
        }
    }
}

impl russh::server::Handler for Server {
    type Error = russh::Error;

    async fn auth_none(&mut self, _user: &str) -> Result<Reply, Self::Error> {
        Ok(self.no(false))
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Reply, Self::Error> {
        self.passwords.lock().unwrap().push(password.to_owned());
        if self.policy == Policy::Closes {
            return Err(russh::Error::Disconnect);
        }
        let ready = self.policy == Policy::Password || self.key_accepted;
        Ok(if ready && user == "me" && password == "pw" {
            Reply::Accept
        } else {
            self.no(false)
        })
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        offered: VerifiedPublicKey<'_>,
    ) -> Result<Reply, Self::Error> {
        self.key_accepted =
            user == "me" && offered.public_key.key_data() == key(2).public_key().key_data();
        Ok(self.no(self.key_accepted))
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _user: &str,
        _submethods: &str,
        response: Option<Response<'a>>,
    ) -> Result<Reply, Self::Error> {
        let answer = response.and_then(|mut answers| answers.next());
        let answer = answer.map(|a| String::from_utf8_lossy(&a).into_owned());
        let wants: &[(&str, &str)] = match self.policy {
            Policy::PasswordQuestion => &[("Password: ", "pw")],
            Policy::PasswordAndCode => &[("Password: ", "pw"), ("Verification code: ", "123")],
            _ => &[("Verification code: ", "123")],
        };
        match answer {
            None => self.questions = 0,
            Some(answer) if answer == wants[self.questions].1 => self.questions += 1,
            Some(_) => return Ok(self.no(false)),
        }
        Ok(match wants.get(self.questions) {
            Some((text, _)) => Self::ask(if text.starts_with('P') {
                "Password: "
            } else {
                "Verification code: "
            }),
            None => Reply::Accept,
        })
    }
}

type Passwords = Arc<Mutex<Vec<String>>>;

/// Starts a server that shows key `seed`.
async fn serve(policy: Policy, seed: u8) -> (u16, Passwords) {
    let mut config = russh::server::Config::default();
    config.keys = vec![key(seed)];
    config.auth_rejection_time = Duration::from_millis(5);
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let passwords = Passwords::default();
    let server = Server {
        policy,
        key_accepted: false,
        questions: 0,
        passwords: passwords.clone(),
    };
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (config, server) = (config.clone(), server.clone());
            tokio::spawn(async move {
                if let Ok(session) = russh::server::run_stream(config, socket, server).await {
                    let _ = session.await;
                }
            });
        }
    });
    (port, passwords)
}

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

fn again(question: &Question) -> bool {
    match question {
        Question::Password { again, .. } | Question::Passphrase { again, .. } => *again,
        question => panic!("not a password: {question:?}"),
    }
}

#[tokio::test]
async fn an_unknown_server_is_trusted_only_by_the_user() {
    let (port, passwords) = serve(Policy::Password, 1).await;
    let desk = Desk::new();
    // No answer: nothing is trusted and no password leaves.
    let error = desk.test(session(port, Auth::Password)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(!desk.known_hosts().exists());
    assert!(passwords.lock().unwrap().is_empty());
    let asked = desk.asked();
    assert!(
        matches!(&asked[..], [Question::HostKey { key, .. }] if *key == host_key(1)),
        "{asked:?}"
    );

    desk.will_answer(&[], false);
    desk.will_answer(&["pw"], false);
    let tested = desk.test(session(port, Auth::Password)).await.unwrap();
    assert_eq!(tested.server.host_key, Some(host_key(1)));
    assert!(tested.server.software.contains("russh"), "{tested:?}");
    assert!(!tested.remembered);

    // From now on only the password is asked for.
    desk.asked();
    desk.will_answer(&["pw"], false);
    desk.test(session(port, Auth::Password)).await.unwrap();
    assert!(matches!(&desk.asked()[..], [Question::Password { .. }]));
}

#[tokio::test]
async fn a_changed_key_is_refused_before_the_password() {
    let (port, passwords) = serve(Policy::Password, 1).await;
    let desk = Desk::new();
    desk.trust(port, 3);
    desk.store.set("s", &"pw".into()).unwrap();
    let error = desk
        .test(Session {
            save_password: true,
            ..session(port, Auth::Password)
        })
        .await
        .unwrap_err();
    assert_eq!(
        error.kind,
        ErrorKind::HostKeyChanged {
            known: Box::new(host_key(3)),
            shown: host_key(1),
        }
    );
    assert!(desk.asked().is_empty());
    assert!(passwords.lock().unwrap().is_empty());
    // The trusted key stays.
    let hosts = KnownHosts::load(&desk.known_hosts()).unwrap();
    assert_eq!(hosts.key("127.0.0.1", port), Some(&host_key(3)));
}

#[tokio::test]
async fn an_unreadable_list_of_servers_stops_the_connection() {
    let (port, _) = serve(Policy::Password, 1).await;
    let desk = Desk::new();
    std::fs::write(desk.known_hosts(), "hosts = 1").unwrap();
    let error = desk.test(session(port, Auth::Password)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::KnownHosts);
    assert!(desk.asked().is_empty());
}

#[tokio::test]
async fn only_the_right_password_is_saved() {
    let (port, passwords) = serve(Policy::Password, 1).await;
    let desk = Desk::new();
    desk.trust(port, 1);
    desk.will_answer(&["wrong"], true);
    desk.will_answer(&["pw"], true);
    assert!(
        desk.test(session(port, Auth::Password))
            .await
            .unwrap()
            .remembered
    );
    let asked = desk.asked();
    assert_eq!(asked.iter().map(again).collect::<Vec<_>>(), [false, true]);
    assert_eq!(desk.store.get("s").unwrap(), Some("pw".into()));

    // The saved one is used without a question.
    let saved = Session {
        save_password: true,
        ..session(port, Auth::Password)
    };
    desk.test(saved.clone()).await.unwrap();
    assert!(desk.asked().is_empty());

    // A saved one that is wrong now is asked for, and three wrong ones
    // are enough.
    desk.store.set("s", &"old".into()).unwrap();
    passwords.lock().unwrap().clear();
    desk.will_answer(&["a"], true);
    desk.will_answer(&["b"], true);
    let error = desk.test(saved).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::LoginRefused);
    assert_eq!(*passwords.lock().unwrap(), ["old", "a", "b"]);
    assert_eq!(desk.store.get("s").unwrap(), Some("old".into()));
}

#[tokio::test]
async fn a_password_also_answers_the_question_for_it() {
    let (port, _) = serve(Policy::PasswordQuestion, 1).await;
    let desk = Desk::new();
    desk.trust(port, 1);
    desk.will_answer(&["wrong"], true);
    desk.will_answer(&["pw"], true);
    let tested = desk.test(session(port, Auth::Password)).await.unwrap();
    assert!(tested.remembered);
    let asked = desk.asked();
    assert_eq!(asked.iter().map(again).collect::<Vec<_>>(), [false, true]);
    assert_eq!(desk.store.get("s").unwrap(), Some("pw".into()));
}

#[tokio::test]
async fn codes_are_asked_for_after_the_password() {
    let (port, _) = serve(Policy::PasswordAndCode, 1).await;
    let desk = Desk::new();
    desk.trust(port, 1);
    desk.store.set("s", &"pw".into()).unwrap();
    desk.will_answer(&["123"], true);
    let saved = Session {
        save_password: true,
        ..session(port, Auth::Password)
    };
    desk.test(saved).await.unwrap();
    let asked = desk.asked();
    assert!(
        matches!(&asked[..], [Question::Interactive { prompts, .. }]
            if prompts[0].text == "Verification code:" && !prompts[0].echo),
        "{asked:?}"
    );
    // The code did not take the place of the password.
    assert_eq!(desk.store.get("s").unwrap(), Some("pw".into()));

    // The kind of login that only answers questions asks for both.
    desk.will_answer(&["pw"], false);
    desk.will_answer(&["123"], false);
    desk.test(session(port, Auth::Interactive)).await.unwrap();
    assert_eq!(desk.asked().len(), 2);
}

#[tokio::test]
async fn keys_with_and_without_a_passphrase() {
    let (port, _) = serve(Policy::KeyAndCode, 1).await;
    let desk = Desk::new();
    desk.trust(port, 1);
    let plain = key(2).to_openssh(LineEnding::LF).unwrap();
    let with_key = |file: String| Session {
        key_file: file,
        ..session(port, Auth::Key)
    };
    desk.will_answer(&["123"], false);
    desk.test(with_key(desk.write_key(&plain))).await.unwrap();
    assert!(matches!(&desk.asked()[..], [Question::Interactive { .. }]));

    let locked = key(2)
        .encrypt(&mut russh::keys::key::safe_rng(), "open")
        .unwrap()
        .to_openssh(LineEnding::LF)
        .unwrap();
    let file = desk.write_key(&locked);
    desk.will_answer(&["shut"], true);
    desk.will_answer(&["open"], true);
    desk.will_answer(&["123"], false);
    assert!(desk.test(with_key(file.clone())).await.unwrap().remembered);
    let asked = desk.asked();
    assert_eq!(
        asked[..2].iter().map(again).collect::<Vec<_>>(),
        [false, true]
    );
    assert_eq!(desk.store.get("s").unwrap(), Some("open".into()));

    for _ in 0..3 {
        desk.will_answer(&["shut"], true);
    }
    let error = desk.test(with_key(file.clone())).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::WrongPassphrase { file });
    desk.asked();
}

#[tokio::test]
async fn a_passphrase_is_never_sent_as_the_password() {
    let (port, passwords) = serve(Policy::KeyAndPassword, 1).await;
    let desk = Desk::new();
    desk.trust(port, 1);
    desk.store.set("s", &"open".into()).unwrap();
    let locked = key(2)
        .encrypt(&mut russh::keys::key::safe_rng(), "open")
        .unwrap()
        .to_openssh(LineEnding::LF)
        .unwrap();
    desk.will_answer(&["pw"], true);
    let tested = desk
        .test(Session {
            key_file: desk.write_key(&locked),
            save_password: true,
            ..session(port, Auth::Key)
        })
        .await
        .unwrap();
    assert_eq!(*passwords.lock().unwrap(), ["pw"]);
    // Nor does the password take the place of the passphrase.
    assert!(!tested.remembered);
    assert_eq!(desk.store.get("s").unwrap(), Some("open".into()));
    assert!(matches!(
        &desk.asked()[..],
        [Question::Password {
            can_remember: false,
            ..
        }]
    ));
}

#[tokio::test]
async fn wrong_key_files_are_explained() {
    let (port, _) = serve(Policy::KeyAndCode, 1).await;
    let desk = Desk::new();
    desk.trust(port, 1);
    let test = |file: String| {
        desk.test(Session {
            key_file: file,
            ..session(port, Auth::Key)
        })
    };
    let missing = desk.dir.path().join("none").display().to_string();
    assert!(matches!(
        test(missing).await.unwrap_err().kind,
        ErrorKind::KeyFileMissing { .. }
    ));
    let public = key(2).public_key().to_openssh().unwrap();
    assert!(matches!(
        test(desk.write_key(&public)).await.unwrap_err().kind,
        ErrorKind::KeyFilePublic { .. }
    ));
    assert!(matches!(
        test(desk.write_key("hello")).await.unwrap_err().kind,
        ErrorKind::KeyFileInvalid { .. }
    ));
    let other = key(5).to_openssh(LineEnding::LF).unwrap();
    assert_eq!(
        test(desk.write_key(&other)).await.unwrap_err().kind,
        ErrorKind::LoginRefused
    );
}

#[tokio::test]
async fn failures_say_what_happened() {
    let desk = Desk::new();
    let (port, _) = serve(Policy::Closes, 1).await;
    desk.trust(port, 1);
    desk.will_answer(&["pw"], false);
    let error = desk.test(session(port, Auth::Password)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Closed);

    let (port, _) = serve(Policy::Password, 1).await;
    desk.trust(port, 1);
    let error = desk
        .test(session(port, Auth::Interactive))
        .await
        .unwrap_err();
    assert_eq!(
        error.kind,
        ErrorKind::MethodUnavailable {
            offered: "password".into()
        }
    );

    // Nothing listens there any more.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let free = listener.local_addr().unwrap().port();
    drop(listener);
    let error = desk.test(session(free, Auth::Password)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::ConnectionRefused);

    let nowhere = Session {
        host: "sondalink.invalid".into(),
        ..session(22, Auth::Password)
    };
    let error = desk.test(nowhere).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::HostNotFound);
}

#[tokio::test]
async fn a_web_server_is_not_an_ssh_server() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = [0; 256];
            let _ = socket.read(&mut request).await;
            let _ = socket
                .write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n")
                .await;
        }
    });
    let error = Desk::new()
        .test(session(port, Auth::Password))
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotSsh, "{error}");
}

/// Starts an SSH agent where the program looks for one.
#[cfg(unix)]
fn start_agent(desk: &Desk) {
    let path = desk.dir.path().join("agent");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    std::env::set_var("SSH_AUTH_SOCK", &path);
    let connections = futures_util::stream::unfold(listener, |listener| async {
        let accepted = listener.accept().await.map(|(stream, _)| stream);
        Some((accepted, listener))
    });
    tokio::spawn(russh::keys::agent::server::serve(Box::pin(connections), ()));
}

#[cfg(windows)]
fn start_agent(_desk: &Desk) {
    use tokio::net::windows::named_pipe::ServerOptions;
    let next = || ServerOptions::new().create(r"\\.\pipe\openssh-ssh-agent");
    let first = next().unwrap();
    let connections = futures_util::stream::unfold(first, move |pipe| async move {
        let connected = pipe.connect().await.map(|()| pipe);
        Some((connected, next().unwrap()))
    });
    tokio::spawn(russh::keys::agent::server::serve(Box::pin(connections), ()));
}

#[tokio::test]
#[cfg_attr(windows, ignore = "takes the place of the ssh-agent of Windows")]
async fn the_keys_of_an_agent_are_tried() {
    use russh::keys::agent::client::AgentClient;
    let (port, _) = serve(Policy::KeyAndCode, 1).await;
    let desk = Desk::new();
    desk.trust(port, 1);
    start_agent(&desk);
    let error = desk.test(session(port, Auth::Agent)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::AgentEmpty);

    #[cfg(unix)]
    let mut agent = AgentClient::connect_env().await.unwrap();
    #[cfg(windows)]
    let mut agent = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent")
        .await
        .unwrap();
    agent.add_identity(&key(7), &[]).await.unwrap();
    let error = desk.test(session(port, Auth::Agent)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::LoginRefused);

    agent.add_identity(&key(2), &[]).await.unwrap();
    desk.will_answer(&["123"], false);
    desk.test(session(port, Auth::Agent)).await.unwrap();
}
