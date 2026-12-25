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
    Answer, ConnectError, Connector, Context, ErrorKind, JumpHost, Login, Question, ServerInfo,
    Step, Typed, User,
};
use crate::edit::{Edited, Editing, Show};
use crate::files::RemoteFs;
use crate::secrets::SecretStore;
use crate::session::{Protocol, Session, Tunnel};
use crate::terminal::{pump, Ended, Flow, Input, Link, Shell, Size};
use crate::transfer::Transfers;
use crate::tunnel::{self, Traffic};

/// More jump hosts one after another than anyone uses.
const MOST_JUMPS: usize = 8;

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
        /// The jump host it is about, if it is not the server itself.
        jump: Option<JumpHost>,
    },
    /// A password of this session is in the password store now.
    PasswordSaved {
        session: String,
    },
    /// It worked or not: a test is over, a terminal is open, or files are.
    Connected {
        request: RequestId,
        result: Result<ServerInfo, ConnectError>,
    },
    /// Something changed in an open tunnel.
    Tunnel {
        request: RequestId,
        /// Connections in it.
        open: usize,
        /// Why the last one did not get through.
        trouble: Option<ConnectError>,
    },
    /// An open terminal ended by itself, or files or a tunnel lost their
    /// connection.
    Closed {
        request: RequestId,
        ended: Ended,
    },
    /// The transfers moved on.
    Transfers(Box<crate::transfer::Summary>),
    /// All files that are open in other programs.
    Edits {
        list: Vec<Edited>,
    },
}

type Listener = Arc<dyn Fn(Event) + Send + Sync>;

/// A session to connect to.
#[derive(Debug, Clone)]
pub struct Target {
    pub session: Session,
    /// Passwords typed in just now or before.
    pub typed: Typed,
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
    /// The passwords the user typed for it, for more connections to the
    /// same server while this one is in use.
    pub typed: Typed,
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
    /// The connections of open tunnels.
    tunnels: HashMap<RequestId, Arc<SharedLink>>,
    questions: HashMap<u64, (RequestId, oneshot::Sender<Option<Answer>>)>,
}

impl State {
    /// A connection that is open already and does for `session`.
    fn link_to(&self, session: &Session) -> Option<Arc<SharedLink>> {
        let terminals = self.terminals.values().map(|t| &t.link);
        let files = self.files.values().map(|f| &f.link);
        let mut links = terminals.chain(files).chain(self.tunnels.values());
        links.find(|link| link.session.same_login(session)).cloned()
    }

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
    /// The saved sessions, to find jump hosts in.
    sessions: Mutex<Vec<Session>>,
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
        state.tunnels.remove(&request);
        state.running.remove(&request)
    }
}

impl Shared {
    pub(crate) fn tell_event(&self, event: Event) {
        (self.listener)(event);
    }

    /// The jump hosts on the way to `session`, the nearest to it first.
    /// One that is not there is an error: going directly instead could
    /// lead to another server of the same address.
    fn jumps(&self, session: &Session) -> Result<Vec<Session>, ConnectError> {
        let sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        let mut jumps: Vec<Session> = Vec::new();
        let mut from = session;
        while !from.jump.is_empty() {
            let known = |other: &Session| other.id == from.jump;
            if known(session) || jumps.iter().any(known) || jumps.len() >= MOST_JUMPS {
                return Err(ConnectError::new(ErrorKind::JumpLoop, ""));
            }
            let jump = sessions.iter().find(|other| known(other));
            let Some(jump) = jump.filter(|j| [j.protocol, from.protocol] == [Protocol::Ssh; 2])
            else {
                return Err(ConnectError::new(ErrorKind::JumpMissing, ""));
            };
            jumps.push(jump.clone());
            from = jump;
        }
        Ok(jumps)
    }

    /// Logs in, on the way of the session. Also returns the passwords that
    /// were typed for it.
    async fn login(
        self: &Arc<Self>,
        window: Option<Window>,
        target: Target,
        bulk: bool,
    ) -> Result<(Login, Typed), ConnectError> {
        let jumps = self.jumps(&target.session)?;
        let keeper = Arc::new(Keeper {
            window,
            shared: self.clone(),
            typed: Mutex::new(target.typed.clone()),
        });
        let mut way: Option<Box<Context>> = None;
        let servers = std::iter::once((target.session, false))
            .chain(jumps.into_iter().map(|jump| (jump, true)))
            .rev();
        for (session, is_jump) in servers {
            way = Some(Box::new(Context {
                jump: way,
                typed: target.typed.get(&session).cloned(),
                can_remember: target.can_remember,
                user: Arc::new(Stop {
                    keeper: keeper.clone(),
                    session: session.clone(),
                    is_jump,
                }),
                secrets: self.secrets.clone(),
                known_hosts: self.known_hosts.clone(),
                bulk,
                session,
            }));
        }
        let Some(context) = way else {
            return Err(ConnectError::new(ErrorKind::Other, ""));
        };
        let login = self.connector.login(&context).await?;
        let mut typed = keeper.typed.lock().unwrap_or_else(PoisonError::into_inner);
        Ok((login, std::mem::take(&mut *typed)))
    }

    fn tell(&self, request: RequestId, result: Result<ServerInfo, ConnectError>) {
        if let Err(error) = &result {
            tracing::warn!("connection: {error}");
        }
        (self.listener)(Event::Connected { request, result });
    }

    /// Logs in to a server whose connection others may use too.
    async fn shared_login(
        self: &Arc<Self>,
        request: RequestId,
        target: Target,
        runtime: tokio::runtime::Handle,
    ) -> Result<Arc<SharedLink>, ConnectError> {
        self.link(Some(Window { request }), target, false, runtime)
            .await
    }

    async fn link(
        self: &Arc<Self>,
        window: Option<Window>,
        target: Target,
        bulk: bool,
        runtime: tokio::runtime::Handle,
    ) -> Result<Arc<SharedLink>, ConnectError> {
        let session = target.session.clone();
        let (login, typed) = self.login(window, target, bulk).await?;
        Ok(Arc::new(SharedLink {
            link: login.link.into(),
            runtime,
            session,
            typed,
        }))
    }

    /// Logs in to carry files. Without `ask`, it fails with
    /// [`ErrorKind::Cancelled`] if only the user could help.
    pub(crate) async fn bulk_login(
        self: &Arc<Self>,
        request: RequestId,
        target: Target,
        ask: bool,
        runtime: tokio::runtime::Handle,
    ) -> Result<Arc<SharedLink>, ConnectError> {
        let window = ask.then_some(Window { request });
        self.link(window, target, true, runtime).await
    }

    /// The questions of `request` do not matter any more.
    pub(crate) fn forget_questions(&self, request: RequestId) {
        self.state().questions.retain(|_, (of, _)| *of != request);
    }

    /// Keeps files open until their connection is lost.
    async fn files(&self, request: RequestId, login: Result<Arc<SharedLink>, ConnectError>) {
        let opened = match login {
            Ok(link) => link.link.files().await.map(|fs| (link, fs)),
            Err(error) => Err(error),
        };
        let (link, fs) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                if self.end(request).is_some() {
                    self.tell(request, Err(error));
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
        self.tell(request, Ok(server));
        let error = fs.closed().await;
        tracing::warn!("files: {error}");
        if self.end(request).is_some() {
            let ended = Ended::Lost { error };
            (self.listener)(Event::Closed { request, ended });
        }
    }

    /// Keeps a tunnel open until its connection is lost.
    async fn tunnel(
        &self,
        request: RequestId,
        login: Result<Arc<SharedLink>, ConnectError>,
        tunnel: Tunnel,
    ) {
        let opened = match login {
            Ok(link) => {
                let opened = tunnel::open(&*link.link, tunnel).await;
                opened.map(|open| (link, open))
            }
            Err(error) => Err(error),
        };
        let (link, open) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                if self.end(request).is_some() {
                    self.tell(request, Err(error));
                }
                return;
            }
        };
        {
            let mut state = self.state();
            if !state.running.contains_key(&request) {
                return;
            }
            state.tunnels.insert(request, link.clone());
        }
        self.tell(request, Ok(link.link.server().clone()));
        let tell = |Traffic { open, trouble }| {
            self.tell_event(Event::Tunnel {
                request,
                open,
                trouble,
            });
        };
        let error = open.run(link.link.clone(), tell).await;
        tracing::warn!("tunnel: {error}");
        drop(link);
        if self.end(request).is_some() {
            let ended = Ended::Lost { error };
            self.tell_event(Event::Closed { request, ended });
        }
    }

    /// Runs an opened terminal until it ends.
    async fn terminal(
        &self,
        request: RequestId,
        login: Result<Arc<SharedLink>, ConnectError>,
        size: Size,
        output: OutputSink,
    ) {
        let opened = match login {
            Ok(link) => {
                let shell = link.link.shell(size.sane()).await;
                shell.map(|shell| (link, shell))
            }
            Err(error) => Err(error),
        };
        let (link, shell) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                if self.end(request).is_some() {
                    self.tell(request, Err(error));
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
        self.tell(request, Ok(server));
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

/// The window that asks the user on behalf of a request.
struct Window {
    request: RequestId,
}

/// One login with everything on its way. Remembers the passwords the user
/// types, as the connection may need them for another one.
struct Keeper {
    /// Without one nobody can be asked.
    window: Option<Window>,
    shared: Arc<Shared>,
    typed: Mutex<Typed>,
}

/// The user, as one server on the way sees them.
struct Stop {
    keeper: Arc<Keeper>,
    session: Session,
    is_jump: bool,
}

#[async_trait]
impl User for Stop {
    async fn ask(&self, question: Question) -> Option<Answer> {
        let is_password = matches!(
            question,
            Question::Password { .. } | Question::Passphrase { .. }
        );
        let shared = &self.keeper.shared;
        let request = self.keeper.window.as_ref()?.request;
        let id = shared.next_question.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        shared.state().questions.insert(id, (request, sender));
        shared.tell_event(Event::Asked {
            request,
            id,
            question,
            jump: self.is_jump.then(|| JumpHost::from(&self.session)),
        });
        let answer = receiver.await.ok().flatten()?;
        if is_password {
            let typed = &self.keeper.typed;
            let mut typed = typed.lock().unwrap_or_else(PoisonError::into_inner);
            typed.set(&self.session, answer.values.first().cloned());
        }
        Some(answer)
    }

    fn step(&self, step: Step) {
        if let Some(Window { request }) = self.keeper.window {
            self.keeper.shared.tell_event(Event::Step { request, step });
        }
    }

    fn password_saved(&self) {
        let session = self.session.id.clone();
        self.keeper
            .shared
            .tell_event(Event::PasswordSaved { session });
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
                sessions: Mutex::default(),
                next_question: AtomicU64::new(1),
            }),
            runtime: Some(runtime),
        })
    }

    /// Connects and logs in to see whether it works; ends with
    /// [`Event::Connected`].
    pub fn test(&self, request: RequestId, target: Target) {
        self.run(request, |shared, _| async move {
            let window = Some(Window { request });
            let result = match shared.login(window, target, false).await {
                Ok((login, _)) => {
                    let server = login.link.server().clone();
                    login.link.close().await;
                    Ok(server)
                }
                Err(error) => Err(error),
            };
            if shared.end(request).is_some() {
                shared.tell(request, result);
            }
        });
    }

    /// Connects and opens a terminal. [`Event::Connected`] tells whether it
    /// worked, and [`Event::Closed`] when it ends by itself.
    pub fn open(&self, request: RequestId, target: Target, size: Size, output: OutputSink) {
        self.run(request, |shared, runtime| async move {
            let login = shared.shared_login(request, target, runtime).await;
            shared.terminal(request, login, size, output).await;
        });
    }

    /// Connects and opens the files of the server, see [`Worker::files`].
    /// The events are those of [`Worker::open`].
    pub fn open_files(&self, request: RequestId, target: Target) {
        self.run(request, |shared, runtime| async move {
            let login = shared.shared_login(request, target, runtime).await;
            shared.files(request, login).await;
        });
    }

    /// Opens a tunnel, on a connection to the server that is there or on a
    /// new one. The events are those of [`Worker::open`], and
    /// [`Event::Tunnel`].
    pub fn open_tunnel(&self, request: RequestId, target: Target, tunnel: Tunnel) {
        let link = self.shared.state().link_to(&target.session);
        self.run(request, |shared, runtime| async move {
            let login = match link {
                Some(link) => Ok(link),
                None => shared.shared_login(request, target, runtime).await,
            };
            shared.tunnel(request, login, tunnel).await;
        });
    }

    /// How many tunnels are open.
    pub fn open_tunnels(&self) -> usize {
        self.shared.state().tunnels.len()
    }

    /// Opens files on the connection of `beside`, without a new login.
    pub fn open_files_beside(&self, request: RequestId, beside: RequestId) {
        let link = self.shared.state().link(beside);
        self.run(request, |shared, _| async move {
            shared.files(request, still_there(link)).await;
        });
    }

    /// The saved sessions, for those that name another as their jump host.
    pub fn sync_sessions(&self, sessions: &[Session]) {
        let mut known = self
            .shared
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        sessions.clone_into(&mut known);
    }

    /// The server `request` is connected to and the passwords typed for it,
    /// to log in once more. They never leave this program.
    pub fn origin(&self, request: RequestId) -> Option<(Session, Typed)> {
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

    /// Starts to look after files that are open in other programs, see
    /// [`Editing`]. Their copies are kept in `root`.
    pub fn editing(&self, root: Option<PathBuf>, show: Show) -> Option<Editing> {
        let runtime = self.runtime.as_ref()?.handle().clone();
        let (files, window) = (self.shared.clone(), self.shared.clone());
        let find = move |session: &Session| {
            let state = files.state();
            let mut open = state.files.values();
            let found = open.find(|files| files.link.session.same_login(session));
            found.map(|files| files.fs.clone())
        };
        let tell = move |list| window.tell_event(Event::Edits { list });
        Some(Editing::start(
            root,
            runtime,
            Box::new(find),
            show,
            Box::new(tell),
        ))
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
            let login = still_there(link);
            shared.terminal(request, login, size, output).await;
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
                    plain: false,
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
                        host_key: None,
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
            typed: Typed::default(),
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
        let session = "s".into();
        let saved = events.recv_timeout(SOON).unwrap();
        assert_eq!(saved, Event::PasswordSaved { session });
        let Event::Connected { result, .. } = events.recv_timeout(SOON).unwrap() else {
            panic!("not the end");
        };
        assert_eq!(result.unwrap().software, "fake");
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
