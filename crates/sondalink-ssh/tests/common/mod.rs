//! The user's side of the tests: a computer with trusted servers, saved
//! passwords and someone who answers questions.

// Not every test uses all of it.
#![allow(dead_code)]

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::ssh_key::PrivateKey;
use sondalink_core::connect::{
    Answer, ConnectError, Connector, Context, Login, Question, ServerInfo, Step, User,
};
use sondalink_core::known_hosts::{HostKey, KnownHosts};
use sondalink_core::secrets::MemoryStore;
use sondalink_core::session::Session;
use sondalink_ssh::Ssh;

pub fn key(seed: u8) -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
}

pub fn host_key(seed: u8) -> HostKey {
    HostKey {
        algorithm: "ssh-ed25519".into(),
        fingerprint: key(seed)
            .public_key()
            .fingerprint(russh::keys::HashAlg::Sha256)
            .to_string(),
    }
}

/// A user with answers prepared; gives up when there are none left.
#[derive(Default)]
pub struct Script {
    answers: Mutex<VecDeque<Answer>>,
    asked: Mutex<Vec<Question>>,
}

#[async_trait]
impl User for Script {
    async fn ask(&self, question: Question) -> Option<Answer> {
        self.asked.lock().unwrap().push(question);
        self.answers.lock().unwrap().pop_front()
    }

    fn step(&self, _step: Step) {}
}

/// What came of a test.
#[derive(Debug)]
pub struct Tested {
    pub server: ServerInfo,
    pub remembered: bool,
}

/// One computer: its trusted servers, its saved passwords and its user.
pub struct Desk {
    pub dir: tempfile::TempDir,
    pub store: Arc<MemoryStore>,
    pub user: Arc<Script>,
    /// Connects as for transfers.
    pub bulk: bool,
}

impl Desk {
    pub fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            store: Arc::default(),
            user: Arc::default(),
            bulk: false,
        }
    }

    pub fn known_hosts(&self) -> PathBuf {
        self.dir.path().join("known_hosts.toml")
    }

    pub fn trust(&self, port: u16, seed: u8) {
        let mut hosts = KnownHosts::load(&self.known_hosts()).unwrap();
        hosts.trust("127.0.0.1", port, host_key(seed));
        hosts.save(&self.known_hosts()).unwrap();
    }

    pub fn will_answer(&self, values: &[&str], remember: bool) {
        self.user.answers.lock().unwrap().push_back(Answer {
            values: values.iter().map(|&v| v.into()).collect(),
            remember,
        });
    }

    /// The questions since the last look.
    pub fn asked(&self) -> Vec<Question> {
        std::mem::take(&mut self.user.asked.lock().unwrap())
    }

    pub fn write_key(&self, text: &str) -> String {
        let path = self.dir.path().join("id");
        std::fs::write(&path, text).unwrap();
        path.display().to_string()
    }

    pub async fn test(&self, session: Session) -> Result<Tested, ConnectError> {
        let login = self.login(session).await?;
        login.link.close().await;
        Ok(Tested {
            server: login.link.server().clone(),
            remembered: login.remembered,
        })
    }

    pub async fn login(&self, session: Session) -> Result<Login, ConnectError> {
        self.login_over(session, None).await
    }

    /// Logs in through the server of `jump`.
    pub async fn login_over(
        &self,
        session: Session,
        jump: Option<Session>,
    ) -> Result<Login, ConnectError> {
        let jump = jump.map(|jump| self.context(jump, None));
        let context = self.context(session, jump);
        tokio::time::timeout(Duration::from_secs(30), Ssh.login(&context))
            .await
            .expect("the login hangs")
    }

    fn context(&self, session: Session, jump: Option<Context>) -> Context {
        Context {
            session,
            jump: jump.map(Box::new),
            typed: None,
            can_remember: true,
            user: self.user.clone(),
            secrets: self.store.clone(),
            known_hosts: Some(self.known_hosts()),
            bulk: self.bulk,
        }
    }
}
