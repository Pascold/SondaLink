//! Connections in the background. The window starts them, answers their
//! questions and hears about them through events; it never waits.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use serde::Serialize;
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

use crate::connect::{
    Answer, ConnectError, Connector, Context, Question, ServerInfo, Step, Tested, User,
};
use crate::secrets::{Secret, SecretStore};
use crate::session::Session;

/// Number of a connection, chosen by the window.
pub type RequestId = u64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum Event {
    Step {
        request: RequestId,
        step: Step,
    },
    /// The connection waits for [`Worker::answer`] to `id`.
    Asked {
        request: RequestId,
        id: u64,
        question: Question,
    },
    Tested {
        request: RequestId,
        /// The session it was for.
        session: String,
        result: Result<ServerInfo, ConnectError>,
        /// A password of the session was saved.
        remembered: bool,
    },
}

type Listener = Arc<dyn Fn(Event) + Send + Sync>;

/// A request to test a session.
#[derive(Debug, Clone)]
pub struct Test {
    pub request: RequestId,
    pub session: Session,
    /// A password typed in just now.
    pub typed: Option<Secret>,
    /// Passwords the user types may be saved for the session.
    pub can_remember: bool,
}

#[derive(Default)]
struct State {
    running: HashMap<RequestId, AbortHandle>,
    questions: HashMap<u64, (RequestId, oneshot::Sender<Option<Answer>>)>,
}

struct Shared {
    connector: Arc<dyn Connector>,
    secrets: Arc<dyn SecretStore>,
    known_hosts: Option<PathBuf>,
    listener: Listener,
    state: Mutex<State>,
    next_question: AtomicU64,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends `request`; false if it has ended already, so that it is told
    /// about once only.
    fn end(&self, request: RequestId) -> Option<AbortHandle> {
        let mut state = self.state();
        state.questions.retain(|_, (of, _)| *of != request);
        state.running.remove(&request)
    }
}

/// The user on the other side of the events.
struct Window {
    request: RequestId,
    shared: Arc<Shared>,
}

#[async_trait]
impl User for Window {
    async fn ask(&self, question: Question) -> Option<Answer> {
        let id = self.shared.next_question.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        self.shared
            .state()
            .questions
            .insert(id, (self.request, sender));
        (self.shared.listener)(Event::Asked {
            request: self.request,
            id,
            question,
        });
        receiver.await.ok().flatten()
    }

    fn step(&self, step: Step) {
        (self.shared.listener)(Event::Step {
            request: self.request,
            step,
        });
    }
}

/// Runs connections on threads of its own. Dropping it ends them.
pub struct Worker {
    shared: Arc<Shared>,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Worker {
    pub fn start(
        connector: Arc<dyn Connector>,
        secrets: Arc<dyn SecretStore>,
        known_hosts: Option<PathBuf>,
        listener: impl Fn(Event) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("sondalink-worker")
            .enable_all()
            .build()?;
        Ok(Self {
            shared: Arc::new(Shared {
                connector,
                secrets,
                known_hosts,
                listener: Arc::new(listener),
                state: Mutex::default(),
                next_question: AtomicU64::new(1),
            }),
            runtime: Some(runtime),
        })
    }

    /// Connects and logs in to see whether it works; ends with
    /// [`Event::Tested`].
    pub fn test(&self, test: Test) {
        let Some(runtime) = &self.runtime else { return };
        let request = test.request;
        let shared = self.shared.clone();
        // Held until the request is listed, so it cannot end before.
        let mut state = self.shared.state();
        let task = runtime.spawn(async move {
            let id = test.session.id.clone();
            let context = Context {
                session: test.session,
                typed: test.typed,
                can_remember: test.can_remember,
                user: Arc::new(Window {
                    request,
                    shared: shared.clone(),
                }),
                secrets: shared.secrets.clone(),
                known_hosts: shared.known_hosts.clone(),
            };
            let result = shared.connector.test(&context).await;
            if shared.end(request).is_some() {
                tell(&shared, request, id, result);
            }
        });
        state.running.insert(request, task.abort_handle());
    }

    /// Answers a question, `None` to give up. An answer to a question
    /// nobody waits for any more is dropped.
    pub fn answer(&self, id: u64, answer: Option<Answer>) {
        let question = self.shared.state().questions.remove(&id);
        if let Some((_, sender)) = question {
            let _ = sender.send(answer);
        }
    }

    /// Gives up a connection. Nothing more is told about it.
    pub fn cancel(&self, request: RequestId) {
        if let Some(task) = self.shared.end(request) {
            task.abort();
        }
    }
}

fn tell(
    shared: &Shared,
    request: RequestId,
    session: String,
    result: Result<Tested, ConnectError>,
) {
    let (result, remembered) = match result {
        Ok(tested) => (Ok(tested.server), tested.remembered),
        Err(error) => {
            tracing::warn!("connection test: {error}");
            (Err(error), false)
        }
    };
    (shared.listener)(Event::Tested {
        request,
        session,
        result,
        remembered,
    });
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Waiting for a stuck password store would keep the window open.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::known_hosts::HostKey;
    use crate::secrets::MemoryStore;

    /// A server whose password is `pw`.
    struct Fake;

    #[async_trait]
    impl Connector for Fake {
        async fn test(&self, context: &Context) -> Result<Tested, ConnectError> {
            context.user.step(Step::Connecting);
            let answer = context
                .ask(Question::Password {
                    user: context.session.user.clone(),
                    host: context.session.host.clone(),
                    again: false,
                    can_remember: context.can_remember,
                    remember: false,
                })
                .await?;
            let password = answer.values.first().cloned().unwrap_or_default();
            assert_eq!(password.expose(), "pw");
            Ok(Tested {
                server: ServerInfo {
                    software: "fake".into(),
                    host_key: HostKey {
                        algorithm: "a".into(),
                        fingerprint: "b".into(),
                    },
                },
                remembered: answer.remember && context.remember(password).await,
            })
        }
    }

    fn start() -> (Worker, mpsc::Receiver<Event>, Arc<MemoryStore>) {
        let (sender, events) = mpsc::channel();
        let store = Arc::new(MemoryStore::default());
        let worker = Worker::start(Arc::new(Fake), store.clone(), None, move |event| {
            let _ = sender.send(event);
        })
        .unwrap();
        (worker, events, store)
    }

    fn test(request: RequestId) -> Test {
        Test {
            request,
            session: Session {
                id: "s".into(),
                ..Session::default()
            },
            typed: None,
            can_remember: true,
        }
    }

    const SOON: Duration = Duration::from_secs(10);

    fn asked(events: &mpsc::Receiver<Event>) -> u64 {
        loop {
            if let Event::Asked { id, .. } = events.recv_timeout(SOON).unwrap() {
                return id;
            }
        }
    }

    #[test]
    fn questions_are_answered_and_passwords_kept() {
        let (worker, events, store) = start();
        worker.test(test(1));
        let id = asked(&events);
        worker.answer(
            id,
            Some(Answer {
                values: vec!["pw".into()],
                remember: true,
            }),
        );
        let Event::Tested {
            result, remembered, ..
        } = events.recv_timeout(SOON).unwrap()
        else {
            panic!("not the end");
        };
        assert_eq!(result.unwrap().software, "fake");
        assert!(remembered);
        assert_eq!(store.get("s").unwrap(), Some("pw".into()));
    }

    #[test]
    fn giving_up_a_question_ends_the_connection() {
        let (worker, events, _) = start();
        worker.test(test(1));
        worker.answer(asked(&events), None);
        let Event::Tested { result, .. } = events.recv_timeout(SOON).unwrap() else {
            panic!("not the end");
        };
        assert_eq!(result.unwrap_err(), ConnectError::cancelled());
    }

    #[test]
    fn a_cancelled_connection_is_silent() {
        let (worker, events, _) = start();
        worker.test(test(1));
        let id = asked(&events);
        worker.cancel(1);
        worker.answer(id, Some(Answer::default()));
        assert!(events.recv_timeout(Duration::from_millis(200)).is_err());
        // The next one is not disturbed.
        worker.test(test(2));
        asked(&events);
    }
}
