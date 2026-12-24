//! Connections in the background. The window starts them, answers their
//! questions and hears about them through events; it never waits.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use serde::Serialize;
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use crate::config::TransferConfig;
use crate::connect::{
    Answer, ConnectError, Connector, Context, ErrorKind, Login, Question, ServerInfo, Step, User,
};
use crate::files::RemoteFs;
use crate::secrets::{Secret, SecretStore};
use crate::session::Session;
use crate::terminal::{pump, Ended, Flow, Input, Link, Shell, Size};
use crate::transfer::Transfers;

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
    /// It worked or not: a test is over, a terminal is open, or files are.
    Connected {
        request: RequestId,
        /// The session it was for.
        session: String,
        result: Result<ServerInfo, ConnectError>,
        /// A password of the session was saved.
        remembered: bool,
    },
    /// An open terminal ended by itself, or files lost their connection.
    Closed {
        request: RequestId,
        ended: Ended,
    },
    /// The transfers moved on.
    Transfers(Box<crate::transfer::Summary>),
}

type Listener = Arc<dyn Fn(Event) + Send + Sync>;

/// A session to connect to.
#[derive(Debug, Clone)]
pub struct Target {
    pub session: Session,
    /// A password typed in just now.
    pub typed: Option<Secret>,
    /// Passwords the user types may be saved for the session.
    pub can_remember: bool,
}

/// Takes the output of a terminal to the window.
pub type OutputSink = Box<dyn Fn(Vec<u8>) + Send + Sync>;

/// A connection in use; the last terminal or files on it close it.
pub(crate) struct SharedLink {
    pub link: Arc<dyn Link>,
    runtime: tokio::runtime::Handle,
    pub session: Session,
    /// The password the user typed for it, for more connections to the
    /// same server while this one is in use.
    pub typed: Option<Secret>,
}

impl Drop for SharedLink {
    fn drop(&mut self) {
        let link = self.link.clone();
        self.runtime.spawn(async move { link.close().await });
    }
}

/// An open terminal, as seen from the window.
struct Terminal {
    link: Arc<SharedLink>,
    input: mpsc::UnboundedSender<Input>,
    flow: Arc<Flow>,
}

/// Open files of a server.
struct Files {
    link: Arc<SharedLink>,
    fs: Arc<dyn RemoteFs>,
}

#[derive(Default)]
struct State {
    running: HashMap<RequestId, AbortHandle>,
    terminals: HashMap<RequestId, Terminal>,
    files: HashMap<RequestId, Files>,
    questions: HashMap<u64, (RequestId, oneshot::Sender<Option<Answer>>)>,
}

impl State {
    /// The connection that `request` uses.
    fn link(&self, request: RequestId) -> Option<Arc<SharedLink>> {
        let terminal = self.terminals.get(&request).map(|t| &t.link);
        terminal
            .or_else(|| self.files.get(&request).map(|f| &f.link))
            .cloned()
    }
}

pub(crate) struct Shared {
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

    /// Ends `request`; `None` if it has ended already, so that it is told
    /// about once only.
    fn end(&self, request: RequestId) -> Option<AbortHandle> {
        let mut state = self.state();
        state.questions.retain(|_, (of, _)| *of != request);
        state.terminals.remove(&request);
        state.files.remove(&request);
        state.running.remove(&request)
    }
}

impl Shared {
    pub(crate) fn tell_event(&self, event: Event) {
        (self.listener)(event);
    }

    async fn login(
        self: &Arc<Self>,
        request: RequestId,
        target: Target,
    ) -> Result<Login, ConnectError> {
        let window = Arc::new(Window {
            request,
            shared: self.clone(),
        });
        self.login_as(window, target, false).await
    }

    async fn login_as(
        &self,
        user: Arc<dyn User>,
        target: Target,
        bulk: bool,
    ) -> Result<Login, ConnectError> {
        let context = Context {
            session: target.session,
            typed: target.typed,
            can_remember: target.can_remember,
            user,
            secrets: self.secrets.clone(),
            known_hosts: self.known_hosts.clone(),
            bulk,
        };
        self.connector.login(&context).await
    }

    fn tell(
        &self,
        request: RequestId,
        session: String,
        result: Result<(ServerInfo, bool), ConnectError>,
    ) {
        let (result, remembered) = match result {
            Ok((server, remembered)) => (Ok(server), remembered),
            Err(error) => {
                tracing::warn!("connection: {error}");
                (Err(error), false)
            }
        };
        (self.listener)(Event::Connected {
            request,
            session,
            result,
            remembered,
        });
    }

    /// Logs in to a server whose connection others may use too.
    async fn shared_login(
        self: &Arc<Self>,
        request: RequestId,
        target: Target,
        runtime: tokio::runtime::Handle,
    ) -> Result<(Arc<SharedLink>, bool), ConnectError> {
        let window = Window {
            request,
            shared: self.clone(),
        };
        let keeper = Arc::new(Keeper::new(Some(window), target.typed.clone()));
        let session = target.session.clone();
        let login = self.login_as(keeper.clone(), target, false).await?;
        Ok(keeper.link(session, login, runtime))
    }

    /// Logs in to carry files. Without `ask`, it fails with
    /// [`ErrorKind::Cancelled`] if only the user could help.
    pub(crate) async fn bulk_login(
        self: &Arc<Self>,
        request: RequestId,
        target: Target,
        ask: bool,
        runtime: tokio::runtime::Handle,
    ) -> Result<(Arc<SharedLink>, bool), ConnectError> {
        let window = ask.then(|| Window {
            request,
            shared: self.clone(),
        });
        let keeper = Arc::new(Keeper::new(window, target.typed.clone()));
        let session = target.session.clone();
        let login = self.login_as(keeper.clone(), target, true).await?;
        Ok(keeper.link(session, login, runtime))
    }

    /// The questions of `request` do not matter any more.
    pub(crate) fn forget_questions(&self, request: RequestId) {
        self.state().questions.retain(|_, (of, _)| *of != request);
    }

    /// Keeps files open until their connection is lost.
    async fn files(
        &self,
        request: RequestId,
        session: String,
        login: Result<(Arc<SharedLink>, bool), ConnectError>,
    ) {
        let opened = match login {
            Ok((link, remembered)) => link.link.files().await.map(|fs| (link, fs, remembered)),
            Err(error) => Err(error),
        };
        let (link, fs, remembered) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                if self.end(request).is_some() {
                    self.tell(request, session, Err(error));
                }
                return;
            }
        };
        let server = link.link.server().clone();
        {
            let mut state = self.state();
            if !state.running.contains_key(&request) {
                return;
            }
            let fs = fs.clone();
            state.files.insert(request, Files { link, fs });
        }
        self.tell(request, session, Ok((server, remembered)));
        let error = fs.closed().await;
        tracing::warn!("files: {error}");
        if self.end(request).is_some() {
            let ended = Ended::Lost { error };
            (self.listener)(Event::Closed { request, ended });
        }
    }

    /// Runs an opened terminal until it ends.
    async fn terminal(
        &self,
        request: RequestId,
        session: String,
        opened: Result<(Arc<SharedLink>, Shell, bool), ConnectError>,
        output: OutputSink,
    ) {
        let (link, shell, remembered) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                if self.end(request).is_some() {
                    self.tell(request, session, Err(error));
                }
                return;
            }
        };
        let Shell {
            mut reader,
            mut writer,
        } = shell;
        let (input, mut inputs) = mpsc::unbounded_channel();
        let flow = Arc::new(Flow::default());
        let server = link.link.server().clone();
        {
            let mut state = self.state();
            if !state.running.contains_key(&request) {
                return;
            }
            let terminal = Terminal {
                link,
                input,
                flow: flow.clone(),
            };
            state.terminals.insert(request, terminal);
        }
        self.tell(request, session, Ok((server, remembered)));
        let write = async {
            while let Some(input) = inputs.recv().await {
                let written = match input {
                    Input::Data(data) => writer.write(data).await,
                    Input::Resize(size) => writer.resize(size.sane()).await,
                };
                if let Err(error) = written {
                    // The reader finds out why, and tells it.
                    tracing::debug!("input was not sent: {error}");
                    break;
                }
            }
            std::future::pending::<Ended>().await
        };
        let ended = tokio::select! {
            ended = pump(&mut *reader, &flow, &*output) => ended,
            ended = write => ended,
        };
        if let Ended::Lost { error } = &ended {
            tracing::warn!("terminal: {error}");
        }
        if self.end(request).is_some() {
            (self.listener)(Event::Closed { request, ended });
        }
    }
}

/// The connection `beside` had, or an error if it is gone.
fn still_there(link: Option<Arc<SharedLink>>) -> Result<Arc<SharedLink>, ConnectError> {
    link.ok_or_else(|| ConnectError::new(ErrorKind::Closed, ""))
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

/// Remembers the password the user types, as the connection may need it
/// for another one.
struct Keeper {
    window: Option<Window>,
    typed: Mutex<Option<Secret>>,
}

impl Keeper {
    fn new(window: Option<Window>, typed: Option<Secret>) -> Self {
        Self {
            window,
            typed: Mutex::new(typed.filter(|typed| !typed.is_empty())),
        }
    }

    fn link(
        &self,
        session: Session,
        login: Login,
        runtime: tokio::runtime::Handle,
    ) -> (Arc<SharedLink>, bool) {
        let mut typed = self.typed.lock().unwrap_or_else(PoisonError::into_inner);
        let link = Arc::new(SharedLink {
            link: login.link.into(),
            runtime,
            session,
            typed: typed.take(),
        });
        (link, login.remembered)
    }
}

#[async_trait]
impl User for Keeper {
    async fn ask(&self, question: Question) -> Option<Answer> {
        let is_password = matches!(
            question,
            Question::Password { .. } | Question::Passphrase { .. }
        );
        let answer = self.window.as_ref()?.ask(question).await?;
        if is_password {
            let mut typed = self.typed.lock().unwrap_or_else(PoisonError::into_inner);
            *typed = answer.values.first().cloned();
        }
        Some(answer)
    }

    fn step(&self, step: Step) {
        if let Some(window) = &self.window {
            window.step(step);
        }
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
    /// [`Event::Connected`].
    pub fn test(&self, request: RequestId, target: Target) {
        self.run(request, |shared, _| async move {
            let id = target.session.id.clone();
            let result = match shared.login(request, target).await {
                Ok(login) => {
                    let server = login.link.server().clone();
                    login.link.close().await;
                    Ok((server, login.remembered))
                }
                Err(error) => Err(error),
            };
            if shared.end(request).is_some() {
                shared.tell(request, id, result);
            }
        });
    }

    /// Connects and opens a terminal. [`Event::Connected`] tells whether it
    /// worked, and [`Event::Closed`] when it ends by itself.
    pub fn open(&self, request: RequestId, target: Target, size: Size, output: OutputSink) {
        self.run(request, |shared, runtime| async move {
            let id = target.session.id.clone();
            let opened = match shared.shared_login(request, target, runtime).await {
                Ok((link, remembered)) => {
                    let shell = link.link.shell(size.sane()).await;
                    shell.map(|shell| (link, shell, remembered))
                }
                Err(error) => Err(error),
            };
            shared.terminal(request, id, opened, output).await;
        });
    }

    /// Connects and opens the files of the server, see [`Worker::files`].
    /// The events are those of [`Worker::open`].
    pub fn open_files(&self, request: RequestId, target: Target) {
        self.run(request, |shared, runtime| async move {
            let id = target.session.id.clone();
            let login = shared.shared_login(request, target, runtime).await;
            shared.files(request, id, login).await;
        });
    }

    /// Opens files on the connection of `beside`, without a new login.
    pub fn open_files_beside(&self, request: RequestId, beside: RequestId) {
        let link = self.shared.state().link(beside);
        self.run(request, |shared, _| async move {
            let login = still_there(link).map(|link| (link, false));
            shared.files(request, String::new(), login).await;
        });
    }

    /// The server `request` is connected to and the password typed for it,
    /// to log in once more. The password never leaves this program.
    pub fn origin(&self, request: RequestId) -> Option<(Session, Option<Secret>)> {
        let link = self.shared.state().link(request)?;
        Some((link.session.clone(), link.typed.clone()))
    }

    /// Starts the queue of transfers, see [`Transfers`]. It is kept in
    /// `file`, or only in memory.
    pub fn transfers(
        &self,
        file: Option<PathBuf>,
        settings: TransferConfig,
    ) -> std::io::Result<Transfers> {
        Transfers::start(self.shared.clone(), file, settings)
    }

    /// The files `request` opened, while they are there.
    pub fn files(&self, request: RequestId) -> Option<Arc<dyn RemoteFs>> {
        let state = self.shared.state();
        state.files.get(&request).map(|files| files.fs.clone())
    }

    /// Opens another terminal on the connection of `beside`, without a new
    /// login.
    pub fn open_beside(
        &self,
        request: RequestId,
        beside: RequestId,
        size: Size,
        output: OutputSink,
    ) {
        let link = self.shared.state().link(beside);
        self.run(request, |shared, _| async move {
            let opened = match still_there(link) {
                Ok(link) => {
                    let shell = link.link.shell(size.sane()).await;
                    shell.map(|shell| (link, shell, false))
                }
                Err(error) => Err(error),
            };
            shared
                .terminal(request, String::new(), opened, output)
                .await;
        });
    }

    fn run<F: Future<Output = ()> + Send + 'static>(
        &self,
        request: RequestId,
        work: impl FnOnce(Arc<Shared>, tokio::runtime::Handle) -> F,
    ) {
        let Some(runtime) = &self.runtime else { return };
        // Held until the request is listed, so it cannot end before.
        let mut state = self.shared.state();
        let task = runtime.spawn(work(self.shared.clone(), runtime.handle().clone()));
        state.running.insert(request, task.abort_handle());
    }

    /// Sends what the user typed to a terminal.
    pub fn input(&self, request: RequestId, input: Input) {
        if let Some(terminal) = self.shared.state().terminals.get(&request) {
            let _ = terminal.input.send(input);
        }
    }

    /// The window has shown `bytes` of the output of a terminal.
    pub fn confirm(&self, request: RequestId, bytes: usize) {
        if let Some(terminal) = self.shared.state().terminals.get(&request) {
            terminal.flow.confirm(bytes);
        }
    }

    /// How many terminals are open.
    pub fn open_terminals(&self) -> usize {
        self.shared.state().terminals.len()
    }

    /// Ends everything, as [`Worker::cancel`] does.
    pub fn cancel_all(&self) {
        let running: Vec<_> = self.shared.state().running.keys().copied().collect();
        for request in running {
            self.cancel(request);
        }
    }

    /// Answers a question, `None` to give up. An answer to a question
    /// nobody waits for any more is dropped.
    pub fn answer(&self, id: u64, answer: Option<Answer>) {
        let question = self.shared.state().questions.remove(&id);
        if let Some((_, sender)) = question {
            let _ = sender.send(answer);
        }
    }

    /// Gives up a connection, or closes a terminal or files. Nothing more
    /// is told about it.
    pub fn cancel(&self, request: RequestId) {
        if let Some(task) = self.shared.end(request) {
            task.abort();
        }
    }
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
    use crate::files::local::LocalFs;
    use crate::known_hosts::HostKey;
    use crate::secrets::MemoryStore;
    use crate::terminal::{Output, ShellReader, ShellWriter};

    /// A server whose password is `pw` and whose shell repeats what is
    /// typed, until `exit`.
    #[derive(Default)]
    struct Fake {
        closed: Arc<AtomicU64>,
    }

    struct FakeLink {
        server: ServerInfo,
        closed: Arc<AtomicU64>,
    }

    struct Echo(tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>);
    struct Keys(tokio::sync::mpsc::UnboundedSender<Vec<u8>>);

    #[async_trait]
    impl Link for FakeLink {
        fn server(&self) -> &ServerInfo {
            &self.server
        }

        async fn shell(&self, _size: Size) -> Result<Shell, ConnectError> {
            let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
            Ok(Shell {
                reader: Box::new(Echo(receiver)),
                writer: Box::new(Keys(sender)),
            })
        }

        async fn files(&self) -> Result<Arc<dyn RemoteFs>, ConnectError> {
            Ok(Arc::new(LocalFs))
        }

        async fn close(&self) {
            self.closed.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[async_trait]
    impl ShellReader for Echo {
        async fn read(&mut self) -> Output {
            match self.0.recv().await {
                Some(data) if data != b"exit" => Output::Data(data),
                _ => Output::Ended(Ended::Exited { status: Some(3) }),
            }
        }
    }

    #[async_trait]
    impl ShellWriter for Keys {
        async fn write(&mut self, data: Vec<u8>) -> Result<(), ConnectError> {
            let _ = self.0.send(data);
            Ok(())
        }

        async fn resize(&mut self, size: Size) -> Result<(), ConnectError> {
            self.write(format!("{}x{}", size.cols, size.rows).into())
                .await
        }
    }

    #[async_trait]
    impl Connector for Fake {
        async fn login(&self, context: &Context) -> Result<Login, ConnectError> {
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
            Ok(Login {
                link: Box::new(FakeLink {
                    server: ServerInfo {
                        software: "fake".into(),
                        host_key: HostKey {
                            algorithm: "a".into(),
                            fingerprint: "b".into(),
                        },
                    },
                    closed: self.closed.clone(),
                }),
                remembered: answer.remember && context.remember(password).await,
            })
        }
    }

    fn start() -> (Worker, mpsc::Receiver<Event>, Arc<MemoryStore>) {
        let (sender, events) = mpsc::channel();
        let store = Arc::new(MemoryStore::default());
        let worker = Worker::start(
            Arc::new(Fake::default()),
            store.clone(),
            None,
            move |event| {
                let _ = sender.send(event);
            },
        )
        .unwrap();
        (worker, events, store)
    }

    fn target() -> Target {
        Target {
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
        worker.test(1, target());
        let id = asked(&events);
        worker.answer(
            id,
            Some(Answer {
                values: vec!["pw".into()],
                remember: true,
            }),
        );
        let Event::Connected {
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
        worker.test(1, target());
        worker.answer(asked(&events), None);
        let Event::Connected { result, .. } = events.recv_timeout(SOON).unwrap() else {
            panic!("not the end");
        };
        assert_eq!(result.unwrap_err(), ConnectError::cancelled());
    }

    #[test]
    fn a_cancelled_connection_is_silent() {
        let (worker, events, _) = start();
        worker.test(1, target());
        let id = asked(&events);
        worker.cancel(1);
        worker.answer(id, Some(Answer::default()));
        assert!(events.recv_timeout(Duration::from_millis(200)).is_err());
        // The next one is not disturbed.
        worker.test(2, target());
        asked(&events);
    }

    /// Opens terminal `request` and answers with the right password.
    fn open(
        worker: &Worker,
        events: &mpsc::Receiver<Event>,
        request: RequestId,
    ) -> mpsc::Receiver<Vec<u8>> {
        let (sender, output) = mpsc::channel();
        let sink = Box::new(move |data| {
            let _ = sender.send(data);
        });
        worker.open(request, target(), Size { cols: 80, rows: 24 }, sink);
        let answer = Answer {
            values: vec!["pw".into()],
            remember: false,
        };
        worker.answer(asked(events), Some(answer));
        connected(events);
        output
    }

    fn connected(events: &mpsc::Receiver<Event>) {
        let event = events.recv_timeout(SOON).unwrap();
        assert!(
            matches!(event, Event::Connected { result: Ok(_), .. }),
            "{event:?}"
        );
    }

    #[test]
    fn terminals_share_a_connection_until_the_last_one_ends() {
        let (sender, events) = mpsc::channel();
        let closed = Arc::new(AtomicU64::new(0));
        let fake = Arc::new(Fake {
            closed: closed.clone(),
        });
        let store = Arc::new(MemoryStore::default());
        let worker = Worker::start(fake, store, None, move |event| {
            let _ = sender.send(event);
        })
        .unwrap();
        let first = open(&worker, &events, 1);
        let (sender, second) = mpsc::channel();
        let size = Size { cols: 80, rows: 24 };
        let sink = Box::new(move |data| {
            let _ = sender.send(data);
        });
        // No question this time.
        worker.open_beside(2, 1, size, sink);
        connected(&events);
        worker.input(1, Input::Data(b"one".to_vec()));
        worker.input(2, Input::Resize(size));
        assert_eq!(first.recv_timeout(SOON).unwrap(), b"one");
        assert_eq!(second.recv_timeout(SOON).unwrap(), b"80x24");
        // Files take part too.
        worker.open_files_beside(3, 2);
        connected(&events);
        assert!(worker.files(3).is_some());
        assert!(worker.files(2).is_none());
        assert_eq!(worker.open_terminals(), 2);

        // One is closed by the user, silently; the other goes on.
        worker.cancel(1);
        worker.input(2, Input::Data(b"two".to_vec()));
        assert_eq!(second.recv_timeout(SOON).unwrap(), b"two");
        assert_eq!(closed.load(Ordering::SeqCst), 0);
        worker.input(2, Input::Data(b"exit".to_vec()));
        let ended = Ended::Exited { status: Some(3) };
        let event = events.recv_timeout(SOON).unwrap();
        assert_eq!(event, Event::Closed { request: 2, ended });
        assert_eq!(worker.open_terminals(), 0);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(closed.load(Ordering::SeqCst), 0);
        worker.cancel(3);
        assert!(worker.files(3).is_none());
        let until = std::time::Instant::now() + SOON;
        while closed.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(closed.load(Ordering::SeqCst), 1);
    }
}
