//! Reaching a server, checking its certificate and logging in.

use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use rustls::SupportedProtocolVersion;
use socket2::{SockRef, TcpKeepalive};
use sondalink_core::connect::{
    clean, ConnectError, Context, ErrorKind, Question, ServerInfo, Step,
};
use sondalink_core::files::RemoteFs;
use sondalink_core::known_hosts::HostKey;
use sondalink_core::reach::{io_error, reach};
use sondalink_core::secrets::Secret;
use sondalink_core::session::Protocol;
use sondalink_core::terminal::{Link, Shell, Size};
use suppaftp::tokio::{AsyncRustlsConnector, AsyncRustlsFtpStream};
use suppaftp::{FtpError, Status};
use tokio_rustls::TlsConnector;

use crate::client::Client;
use crate::error::text;
use crate::files::{end, settle, Control, Ftp};
use crate::text::Letters;
use crate::tls::{self, Doubt, VERSIONS};

/// How long the greeting and the start of the encryption may take.
const GREETING_LIMIT: Duration = Duration::from_secs(20);
/// How long the answer to a password may take. Some servers wait on
/// purpose.
const LOGIN_LIMIT: Duration = Duration::from_secs(60);
/// How often something is sent on a connection nobody uses.
const KEEPALIVE: Duration = Duration::from_secs(30);
/// After a question that took longer the server may have hung up.
const PATIENCE: Duration = Duration::from_secs(10);
/// Passwords asked for, and certificates.
const TRIES: usize = 3;
/// What public servers expect in place of a password.
const NOBODY: &str = "anonymous@";

/// A connection that did not come about.
enum Failure {
    /// The user may still trust the certificate.
    Doubt(Box<Doubt>),
    Error(ConnectError),
}

impl From<ConnectError> for Failure {
    fn from(error: ConnectError) -> Self {
        Self::Error(error)
    }
}

fn is_full(text: &str) -> bool {
    let text = text.to_lowercase();
    ["too many", "maximum", "limit", "try again later"]
        .iter()
        .any(|word| text.contains(word))
}

/// What went wrong before the login; `kind` stands for a no of the
/// server.
fn greeting_error(error: FtpError, kind: ErrorKind) -> ConnectError {
    match error {
        FtpError::ConnectionError(error) => io_error(&error),
        FtpError::SecureError(error) => ConnectError::new(ErrorKind::Tls, error),
        FtpError::UnexpectedResponse(response) => {
            let text = text(&response);
            let kind = match response.status {
                _ if is_full(&text) => ErrorKind::TooMany,
                Status::NotAvailable => ErrorKind::Closed,
                _ => kind,
            };
            ConnectError::new(kind, text)
        }
        error => ConnectError::new(ErrorKind::NotFtp, error),
    }
}

fn login_error(error: FtpError, protocol: Protocol) -> ConnectError {
    match error {
        // The password has a character the server cannot have.
        FtpError::ConnectionError(error) if error.kind() == std::io::ErrorKind::InvalidInput => {
            ConnectError::new(ErrorKind::LoginRefused, error)
        }
        error => {
            let mut error = greeting_error(error, ErrorKind::LoginRefused);
            let detail = error.detail.to_lowercase();
            let wants_tls = ["encrypt", "ssl", "tls", "secure"]
                .iter()
                .any(|word| detail.contains(word));
            if error.kind == ErrorKind::LoginRefused && protocol == Protocol::Ftp && wants_tls {
                error.kind = ErrorKind::NeedsTls;
            }
            error
        }
    }
}

type Connected = (AsyncRustlsFtpStream, Option<HostKey>);

/// Connects, encrypted with `version` of TLS or not at all.
async fn attempt(
    context: &Context,
    version: Option<&'static SupportedProtocolVersion>,
    trusted: Option<&HostKey>,
) -> Result<Connected, Failure> {
    let session = &context.session;
    let tcp = reach(&session.host, session.port, context.bulk).await?;
    // A transfer leaves this connection alone for hours, and a firewall
    // may forget it.
    let alive = TcpKeepalive::new()
        .with_time(KEEPALIVE)
        .with_interval(KEEPALIVE);
    if let Err(error) = SockRef::from(&tcp).set_tcp_keepalive(&alive) {
        tracing::debug!("no keepalive: {error}");
    }
    let greet = AsyncRustlsFtpStream::connect_with_stream;
    let Some(version) = version else {
        return match greet(tcp).await {
            Ok(stream) => Ok((stream, None)),
            Err(error) => Err(greeting_error(error, ErrorKind::NotFtp).into()),
        };
    };
    let (config, shown) =
        tls::config(version, trusted).map_err(|error| ConnectError::new(ErrorKind::Tls, error))?;
    let connector = AsyncRustlsConnector::from(TlsConnector::from(Arc::new(config)));
    let connected = if session.protocol == Protocol::FtpsImplicit {
        // The library calls this deprecated, as the standard does. Some
        // servers have nothing else.
        let connect = AsyncRustlsFtpStream::connect_secure_implicit_with_stream;
        match connect(tcp, connector, &session.host).await {
            Ok(mut stream) => protect(&mut stream).await.map(|()| stream),
            Err(error) => Err(greeting_error(error, ErrorKind::NotFtp)),
        }
    } else {
        match greet(tcp).await {
            // A no to any part of it ends here: nothing goes unencrypted.
            Ok(stream) => stream
                .into_secure(connector, &session.host)
                .await
                .map_err(|error| greeting_error(error, ErrorKind::NoTls)),
            Err(error) => Err(greeting_error(error, ErrorKind::NotFtp)),
        }
    };
    let mut shown = shown.lock().unwrap_or_else(PoisonError::into_inner);
    match connected {
        Ok(stream) => Ok((stream, shown.key.take())),
        Err(error) => Err(match shown.doubt.take() {
            Some(doubt) => Failure::Doubt(Box::new(doubt)),
            None => Failure::Error(error),
        }),
    }
}

/// Has the data encrypted too.
async fn protect(stream: &mut AsyncRustlsFtpStream) -> Result<(), ConnectError> {
    for command in ["PBSZ 0", "PROT P"] {
        stream
            .custom_command(command, &[Status::CommandOk])
            .await
            .map_err(|error| greeting_error(error, ErrorKind::NoTls))?;
    }
    Ok(())
}

async fn connect(context: &Context, trusted: Option<&HostKey>) -> Result<Connected, Failure> {
    let limited = |version| async move {
        let attempt = attempt(context, version, trusted);
        match tokio::time::timeout(GREETING_LIMIT, attempt).await {
            Ok(result) => result,
            Err(error) => Err(ConnectError::new(ErrorKind::TimedOut, error).into()),
        }
    };
    if context.session.protocol == Protocol::Ftp {
        return limited(None).await;
    }
    let mut first = None;
    for version in VERSIONS {
        match limited(Some(version)).await {
            Err(Failure::Error(error)) if error.kind == ErrorKind::Tls => {
                first.get_or_insert(error);
            }
            result => return result,
        }
    }
    let error = first.unwrap_or_else(|| ConnectError::new(ErrorKind::Tls, ""));
    Err(error.into())
}

/// Connects, and asks about a certificate that proves nothing.
async fn connect_trusted(
    context: &Context,
    trusted: &mut Option<HostKey>,
) -> Result<Connected, ConnectError> {
    for _ in 0..TRIES {
        let doubt = match connect(context, trusted.as_ref()).await {
            Ok(connected) => return Ok(connected),
            Err(Failure::Error(error)) => return Err(error),
            Err(Failure::Doubt(doubt)) => doubt,
        };
        // Asked without a connection, as the user may take their time to
        // compare the fingerprint. The next one must show the same.
        context
            .ask(Question::Certificate {
                host: context.session.host.clone(),
                port: context.session.port,
                key: doubt.key.clone(),
                reason: doubt.reason,
                detail: doubt.detail,
                changed: trusted.is_some(),
            })
            .await?;
        context.trust(doubt.key.clone()).await?;
        *trusted = Some(doubt.key);
    }
    Err(ConnectError::new(
        ErrorKind::Tls,
        "the server shows another certificate every time",
    ))
}

/// The name of the program in `220 (vsFTPd 3.0.5)`.
fn software(greeting: &str) -> String {
    let greeting = clean(greeting);
    let line = greeting.lines().next().unwrap_or_default();
    let line = line.trim_start_matches(|c: char| c.is_ascii_digit());
    line.trim_matches(|c: char| c.is_whitespace() || "-()".contains(c))
        .to_owned()
}

/// A connection that is logged in.
pub struct Connection {
    control: Control,
    server: ServerInfo,
    remembered: bool,
}

impl Connection {
    pub async fn open(context: &Context) -> Result<Self, ConnectError> {
        context.user.step(Step::Connecting);
        // The place may be known as an SSH server.
        let known = context.known_key().await?;
        let mut trusted = known.filter(|key| key.algorithm == tls::CERTIFICATE);
        let session = &context.session;
        let (mut stream, mut host_key) = connect_trusted(context, &mut trusted).await?;
        let mut password = context.first_secret().await?;
        if password.is_none() && session.user.eq_ignore_ascii_case("anonymous") {
            password = Some(Secret::from(NOBODY));
        }
        let mut remember = false;
        for attempt in 0..TRIES {
            let secret = match password.take() {
                Some(secret) => secret,
                None => {
                    let asked = Instant::now();
                    let answer = context
                        .ask(Question::Password {
                            user: session.user.clone(),
                            host: session.host.clone(),
                            plain: session.protocol == Protocol::Ftp,
                            again: attempt > 0,
                            can_remember: context.can_remember,
                            remember: context.can_remember && session.save_password,
                        })
                        .await?;
                    remember = answer.remember;
                    // Many servers hang up after a wrong password too.
                    if attempt > 0 || asked.elapsed() > PATIENCE {
                        context.user.step(Step::Connecting);
                        (stream, host_key) = connect_trusted(context, &mut trusted).await?;
                    }
                    answer.values.into_iter().next().unwrap_or_default()
                }
            };
            context.user.step(Step::LoggingIn);
            stream.set_encoding(Letters(session.charset)).await;
            let login = stream.login(&*session.user, secret.expose());
            let result = match tokio::time::timeout(LOGIN_LIMIT, login).await {
                Ok(result) => result.map_err(|error| login_error(error, session.protocol)),
                Err(error) => Err(ConnectError::new(ErrorKind::TimedOut, error)),
            };
            match result {
                Ok(()) => {
                    let remembered = remember && context.remember(secret).await;
                    let software = software(stream.get_welcome_msg().unwrap_or_default());
                    let server = ServerInfo { software, host_key };
                    return Self::start(context, stream, server, remembered).await;
                }
                Err(error) if error.kind == ErrorKind::LoginRefused && attempt + 1 < TRIES => {
                    tracing::debug!("refused: {}", error.detail);
                }
                Err(error) => return Err(error),
            }
        }
        Err(ConnectError::new(ErrorKind::LoginRefused, ""))
    }

    async fn start(
        context: &Context,
        stream: AsyncRustlsFtpStream,
        server: ServerInfo,
        remembered: bool,
    ) -> Result<Self, ConnectError> {
        let client = Client::new(stream, context.session.charset, context.bulk)
            .await
            .map_err(|fault| match fault.lost {
                Some(lost) => *lost,
                None => ConnectError::new(ErrorKind::Other, fault.error.detail),
            })?;
        let control = Control::new(client);
        keep_alive(&control);
        Ok(Self {
            control,
            server,
            remembered,
        })
    }

    /// The password the user typed was saved.
    pub fn remembered(&self) -> bool {
        self.remembered
    }
}

/// Sends something now and then for as long as someone has the
/// connection.
fn keep_alive(control: &Control) {
    let client = Arc::downgrade(&control.client);
    let ending = control.ending.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(KEEPALIVE).await;
            let Some(client) = client.upgrade() else {
                return;
            };
            // Whoever uses it now keeps it alive.
            let Ok(mut guard) = client.try_lock_owned() else {
                continue;
            };
            let Some(client) = guard.as_mut() else {
                return;
            };
            if client.used.elapsed() < KEEPALIVE / 2 {
                continue;
            }
            if let Err(fault) = client.stay().await {
                settle(fault, &mut guard, &ending);
            }
        }
    });
}

#[async_trait]
impl Link for Connection {
    fn server(&self) -> &ServerInfo {
        &self.server
    }

    async fn shell(&self, _size: Size) -> Result<Shell, ConnectError> {
        Err(ConnectError::new(ErrorKind::NoShell, "FTP has no terminal"))
    }

    async fn files(&self) -> Result<Arc<dyn RemoteFs>, ConnectError> {
        Ok(Arc::new(Ftp::new(self.control.clone()).await?))
    }

    async fn close(&self) {
        let goodbye = async {
            if let Some(mut client) = self.control.client.lock().await.take() {
                client.quit().await;
            }
        };
        // A dead server gives no answer, and a transfer does not end.
        let _ = tokio::time::timeout(Duration::from_secs(2), goodbye).await;
        end(
            &self.control.ending,
            ConnectError::new(ErrorKind::Closed, ""),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_greeting_names_the_software() {
        for (greeting, name) in [
            ("220 (vsFTPd 3.0.5)", "vsFTPd 3.0.5"),
            ("220 ProFTPD Server ready.", "ProFTPD Server ready."),
            (
                "220---------- Welcome to Pure-FTPd [TLS] ----------\r\n220-You are user 1",
                "Welcome to Pure-FTPd [TLS]",
            ),
            ("", ""),
        ] {
            assert_eq!(software(greeting), name);
        }
    }
}
