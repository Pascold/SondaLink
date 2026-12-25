//! The user's side of the tests: a computer with trusted servers, saved
//! passwords and someone who answers questions.

// Not every test uses all of it.
#![allow(dead_code)]

pub mod server;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sondalink_core::config::TransferConfig;
use sondalink_core::connect::Typed;
use sondalink_core::connect::{
    Answer, ConnectError, Connector as _, Context, Login, Question, Step, User,
};
use sondalink_core::files::{FileError, RemoteFs, Start};
use sondalink_core::secrets::MemoryStore;
use sondalink_core::session::{Protocol, Session};
use sondalink_core::transfer::{Decision, Summary, Tab, Wanted};
use sondalink_core::worker::{Event, Worker};
use sondalink_ftp::Ftp;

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

/// One computer: its trusted servers, its saved passwords and its user.
pub struct Desk {
    pub dir: tempfile::TempDir,
    pub store: Arc<MemoryStore>,
    pub user: Arc<Script>,
}

impl Desk {
    pub fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            store: Arc::default(),
            user: Arc::default(),
        }
    }

    pub fn known_hosts(&self) -> PathBuf {
        self.dir.path().join("known_hosts.toml")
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

    pub async fn login(&self, session: Session) -> Result<Login, ConnectError> {
        let context = Context {
            session,
            jump: None,
            typed: None,
            can_remember: true,
            user: self.user.clone(),
            secrets: self.store.clone(),
            known_hosts: Some(self.known_hosts()),
            bulk: false,
        };
        tokio::time::timeout(Duration::from_secs(60), Ftp.login(&context))
            .await
            .expect("the login hangs")
    }
}

pub fn session(protocol: Protocol, port: u16) -> Session {
    Session {
        id: "s".into(),
        protocol,
        host: "127.0.0.1".into(),
        port,
        user: "me".into(),
        ..Session::default()
    }
}

/// Bytes that are different everywhere.
pub fn bytes(size: usize) -> Vec<u8> {
    let mut state = 1_u32;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state.to_le_bytes()[0]
    };
    (0..size).map(next).collect()
}

pub async fn get(fs: &dyn RemoteFs, path: &str, from: u64) -> Result<Vec<u8>, FileError> {
    let mut reader = fs.read(path, from, None).await?;
    let mut all = Vec::new();
    while let Some(piece) = reader.read().await? {
        all.extend(piece);
    }
    Ok(all)
}

/// Writes a file and gives it a date.
pub async fn put(
    fs: &dyn RemoteFs,
    path: &str,
    start: Start,
    data: &[u8],
) -> Result<sondalink_core::files::Meta, FileError> {
    let mut writer = fs.write(path, start).await?;
    for piece in data.chunks(writer.piece()) {
        writer.write(piece.to_vec()).await?;
    }
    writer.finish(Some(1_700_000_000)).await
}

/// Runs one transfer through the queue, and answers what it asks.
pub fn transfer(
    desk: &Desk,
    server: (Protocol, u16),
    wanted: Wanted,
    decision: Option<Decision>,
) -> Summary {
    let (sender, events) = mpsc::channel();
    let known_hosts = Some(desk.known_hosts());
    let listener = move |event| {
        let _ = sender.send(event);
    };
    let worker = Worker::start(Arc::new(Ftp), desk.store.clone(), known_hosts, listener).unwrap();
    let transfers = worker.transfers(None, TransferConfig::default()).unwrap();
    transfers.add(
        &session(server.0, server.1),
        Typed::new(&session(server.0, server.1), "pw".into()),
        vec![wanted],
    );
    loop {
        match events.recv_timeout(Duration::from_secs(120)).unwrap() {
            Event::Transfers(summary) => {
                if let (Some(question), Some(decision)) = (&summary.question, decision) {
                    transfers.answer(question.id, decision, true);
                } else if summary.queued == 0 && transfers.summary().queued == 0 {
                    for row in transfers.rows(Tab::Failed, 0, 5) {
                        println!("{}: {:?}", row.name, row.error);
                    }
                    return *summary;
                }
            }
            // A certificate.
            Event::Asked { id, .. } => worker.answer(id, Some(Default::default())),
            _ => {}
        }
    }
}
