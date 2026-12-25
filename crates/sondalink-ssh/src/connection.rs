//! Reaching a server and checking its key.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use russh::client::ChannelOpenHandle;
use russh::client::{self, DisconnectReason, Handle, Msg};
use russh::keys::{Algorithm, HashAlg, PublicKeyOrCertificate};
use russh::{Channel, ChannelStream, Error as Ssh, Preferred};
use sondalink_core::connect::{
    clean, ConnectError, Context, ErrorKind, Question, ServerInfo, Step,
};
use sondalink_core::files::RemoteFs;
use sondalink_core::known_hosts::HostKey;
use sondalink_core::reach::{io_error, reach};
use sondalink_core::terminal::{Link, Shell, Size};
use sondalink_core::tunnel::{RemoteListener, Stream};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::watch;

use crate::greeting::Greeted;
use crate::ports::Ports;

/// How long the key exchange may take.
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(20);
/// How long the server may take to reach another one.
const DIAL_LIMIT: Duration = Duration::from_secs(20);
/// Keeps idle connections open through firewalls that drop quiet ones.
const KEEPALIVE: Duration = Duration::from_secs(30);

/// Output the server may send before it is read. Less than the default of
/// the library, so little of it comes after a Ctrl+C.
const WINDOW: u32 = 512 * 1024;
/// The same for a connection that only carries files. With a delay of
/// 50 ms it allows about 160 MB/s.
const BULK_WINDOW: u32 = 8 * 1024 * 1024;
/// Why a connection ended; empty while it is there.
pub(crate) type Ending = Arc<watch::Sender<Option<ConnectError>>>;

/// What a handshake learned about the server.
#[derive(Debug, Default)]
struct Seen {
    software: String,
    key: Option<HostKey>,
}

/// Lets a server in only if it shows the trusted key.
pub(crate) struct Client {
    trusted: Option<HostKey>,
    seen: Arc<Mutex<Seen>>,
    ending: Ending,
    ports: Ports,
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // Certificates are not asked for, so a server that sends one is
        // not taken at its word.
        let PublicKeyOrCertificate::PublicKey { key, .. } = server_key else {
            return Ok(false);
        };
        let key = HostKey {
            algorithm: key.algorithm().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        };
        let accepted = self
            .trusted
            .as_ref()
            .is_some_and(|trusted| trusted.fingerprint == key.fingerprint);
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).key = Some(key);
        Ok(accepted)
    }

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        _names: &russh::Names,
        session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let id = String::from_utf8_lossy(session.remote_sshid()).into_owned();
        let software = id.strip_prefix("SSH-2.0-").unwrap_or(&id);
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .software = clean(software);
        Ok(())
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: Channel<Msg>,
        connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        // Without an answer it is refused.
        if let Some(place) = self.ports.place(connected_address, connected_port) {
            reply.accept().await;
            place.send(channel.into_stream());
        }
        Ok(())
    }

    async fn disconnected(
        &mut self,
        reason: DisconnectReason<Self::Error>,
    ) -> Result<(), Self::Error> {
        let (error, result) = match reason {
            DisconnectReason::ReceivedDisconnect(info) => {
                (ConnectError::new(ErrorKind::Closed, info.message), Ok(()))
            }
            DisconnectReason::Error(error) => (ssh_error(&error), Err(error)),
        };
        self.ending.send_replace(Some(error));
        result
    }
}

/// The settings of a connection. A server has keys of several kinds; the
/// kind that is trusted already is asked for first, or another good key
/// would look like a changed one.
fn config(trusted: Option<&HostKey>, bulk: bool) -> Arc<client::Config> {
    let mut preferred = Preferred::DEFAULT;
    if let Some(trusted) = trusted {
        let is_trusted = |algorithm: &Algorithm| match algorithm {
            // One RSA key signs with several algorithms.
            Algorithm::Rsa { .. } => trusted.algorithm == "ssh-rsa",
            algorithm => algorithm.as_str() == trusted.algorithm,
        };
        let mut algorithms = preferred.key.into_owned();
        algorithms.sort_by_key(|algorithm| !is_trusted(algorithm));
        preferred.key = algorithms.into();
    }
    let mut config = client::Config::default();
    config.keepalive_interval = Some(KEEPALIVE);
    config.keepalive_max = 4;
    config.nodelay = true;
    config.window_size = if bulk { BULK_WINDOW } else { WINDOW };
    config.preferred = preferred;
    Arc::new(config)
}

pub(crate) fn ssh_error(error: &russh::Error) -> ConnectError {
    let kind = match error {
        Ssh::IO(error) => return io_error(error),
        Ssh::Version => ErrorKind::NotSsh,
        Ssh::NoCommonAlgo { .. } => ErrorKind::NoCommonAlgorithm,
        Ssh::ConnectionTimeout | Ssh::KeepaliveTimeout | Ssh::InactivityTimeout => {
            ErrorKind::TimedOut
        }
        Ssh::Disconnect | Ssh::HUP | Ssh::SendError | Ssh::RecvError => ErrorKind::Closed,
        _ => ErrorKind::Other,
    };
    ConnectError::new(kind, error)
}

type Handshake = (Result<(Handle<Client>, Ending, Ports), russh::Error>, Seen);

/// Connects, over the jump host if there is one, and exchanges keys; only
/// a server with the `trusted` key gets past that. Also returns what was
/// seen of the server.
async fn handshake(
    context: &Context,
    jump: Option<&Connection>,
    trusted: Option<HostKey>,
) -> Result<Handshake, ConnectError> {
    let (host, port) = (&context.session.host, context.session.port);
    match jump {
        Some(jump) => {
            let stream = jump
                .stream_to(host, port)
                .await
                .map_err(|error| match error {
                    russh::Error::ChannelOpenFailure(_) => {
                        ConnectError::new(ErrorKind::JumpRefused, error)
                    }
                    error => ssh_error(&error),
                })?;
            exchange_keys(context, stream, trusted).await
        }
        None => {
            let stream = reach(host, port, context.bulk).await?;
            exchange_keys(context, stream, trusted).await
        }
    }
}

async fn exchange_keys(
    context: &Context,
    stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    trusted: Option<HostKey>,
) -> Result<Handshake, ConnectError> {
    let (stream, greeting) = Greeted::new(stream);
    let seen = Arc::new(Mutex::new(Seen::default()));
    let config = config(trusted.as_ref(), context.bulk);
    let ending = Ending::default();
    let ports = Ports::default();
    let client = Client {
        trusted,
        seen: seen.clone(),
        ending: ending.clone(),
        ports: ports.clone(),
    };
    let connecting = client::connect_stream(config, stream, client);
    let result = tokio::time::timeout(HANDSHAKE_LIMIT, connecting)
        .await
        .unwrap_or(Err(russh::Error::ConnectionTimeout));
    if let (Err(_), Some(line)) = (&result, greeting.of_another_protocol()) {
        return Err(ConnectError::new(ErrorKind::NotSsh, line));
    }
    let seen = std::mem::take(&mut *seen.lock().unwrap_or_else(PoisonError::into_inner));
    Ok((result.map(|handle| (handle, ending, ports)), seen))
}

/// A connection that is logged in.
pub struct Connection {
    handle: Arc<Handle<Client>>,
    ending: Ending,
    ports: Ports,
    server: ServerInfo,
    remembered: bool,
    /// The connection this one goes through.
    jump: Option<Box<Connection>>,
}

impl Connection {
    /// Connects, asks about an unknown key and logs in. A jump host comes
    /// first, with its own key and login.
    pub async fn open(context: &Context) -> Result<Self, ConnectError> {
        let jump = match &context.jump {
            Some(way) => {
                let opened = Box::pin(Self::open(way)).await;
                Some(Box::new(opened.map_err(|error| ConnectError {
                    // It may have come from one further away.
                    jump: (error.jump).or_else(|| Some(Box::new((&way.session).into()))),
                    ..error
                })?))
            }
            None => None,
        };
        Self::open_over(context, jump).await
    }

    async fn open_over(
        context: &Context,
        jump: Option<Box<Connection>>,
    ) -> Result<Self, ConnectError> {
        context.user.step(Step::Connecting);
        let known = context.known_key().await?;
        let (result, seen) = handshake(context, jump.as_deref(), known.clone()).await?;
        let ((mut handle, ending, ports), seen) = match (result, seen.key, known) {
            (Err(russh::Error::UnknownKey), Some(shown), Some(known)) => {
                return Err(changed(known, shown));
            }
            (Err(russh::Error::UnknownKey), Some(shown), None) => {
                // The user may take their time to compare the key, longer
                // than a server waits. So it is asked without a
                // connection, and the next one must show the same key.
                context
                    .ask(Question::HostKey {
                        host: context.session.host.clone(),
                        port: context.session.port,
                        key: shown.clone(),
                    })
                    .await?;
                context.trust(shown.clone()).await?;
                match handshake(context, jump.as_deref(), Some(shown.clone())).await? {
                    (Ok(handle), seen) => (handle, seen),
                    (Err(russh::Error::UnknownKey), Seen { key: Some(now), .. }) => {
                        return Err(changed(shown, now));
                    }
                    (Err(error), _) => return Err(ssh_error(&error)),
                }
            }
            (Err(error), ..) => return Err(ssh_error(&error)),
            (Ok(handle), key, _) => (
                handle,
                Seen {
                    software: seen.software,
                    key,
                },
            ),
        };
        let Some(host_key) = seen.key else {
            return Err(ConnectError::new(
                ErrorKind::Other,
                "the server showed no key",
            ));
        };
        context.user.step(Step::LoggingIn);
        let remembered = crate::login::login(&mut handle, context).await?;
        Ok(Self {
            handle: Arc::new(handle),
            ending,
            ports,
            server: ServerInfo {
                software: seen.software,
                host_key: Some(host_key),
            },
            remembered,
            jump,
        })
    }

    /// Lets the server open a TCP connection of its own to `host`.
    async fn stream_to(&self, host: &str, port: u16) -> Result<ChannelStream<Msg>, russh::Error> {
        let opening = self
            .handle
            .channel_open_direct_tcpip(host, port.into(), "127.0.0.1", 0);
        match tokio::time::timeout(DIAL_LIMIT, opening).await {
            Ok(channel) => Ok(channel?.into_stream()),
            Err(_) => Err(russh::Error::ConnectionTimeout),
        }
    }

    /// The password the user typed was saved.
    pub fn remembered(&self) -> bool {
        self.remembered
    }
}

#[async_trait]
impl Link for Connection {
    fn server(&self) -> &ServerInfo {
        &self.server
    }

    async fn shell(&self, size: Size) -> Result<Shell, ConnectError> {
        crate::shell::open(&self.handle, self.ending.clone(), size).await
    }

    async fn files(&self) -> Result<Arc<dyn RemoteFs>, ConnectError> {
        let files = crate::sftp::open(&self.handle, self.ending.clone()).await?;
        Ok(Arc::new(files))
    }

    async fn dial(&self, host: &str, port: u16) -> Result<Box<dyn Stream>, ConnectError> {
        match self.stream_to(host, port).await {
            Ok(stream) => Ok(Box::new(stream)),
            // The connection itself is fine.
            Err(error @ (Ssh::ChannelOpenFailure(_) | Ssh::ConnectionTimeout)) => {
                Err(ConnectError::new(ErrorKind::DialRefused, error))
            }
            Err(error) => Err(ssh_error(&error)),
        }
    }

    async fn listen(&self, host: &str, port: u16) -> Result<Box<dyn RemoteListener>, ConnectError> {
        crate::ports::listen(&self.handle, &self.ports, host, port).await
    }

    async fn closed(&self) -> ConnectError {
        let mut ending = self.ending.subscribe();
        let lost = ending.wait_for(Option::is_some).await;
        lost.ok()
            .and_then(|error| error.clone())
            .unwrap_or_else(|| ConnectError::new(ErrorKind::Closed, ""))
    }

    async fn close(&self) {
        let goodbye = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "en");
        // The answer does not matter, and a dead server gives none.
        let _ = tokio::time::timeout(Duration::from_secs(2), goodbye).await;
        if let Some(jump) = &self.jump {
            jump.close().await;
        }
    }
}

fn changed(known: HostKey, shown: HostKey) -> ConnectError {
    let detail = format!(
        "{} {} instead of {} {}",
        shown.algorithm, shown.fingerprint, known.algorithm, known.fingerprint
    );
    ConnectError::new(
        ErrorKind::HostKeyChanged {
            known: Box::new(known),
            shown,
        },
        detail,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trusted_kind_of_key_is_asked_for_first() {
        let first = |algorithm: &str| {
            let key = HostKey {
                algorithm: algorithm.into(),
                fingerprint: String::new(),
            };
            config(Some(&key), false).preferred.key[0].clone()
        };
        assert!(matches!(first("ssh-rsa"), Algorithm::Rsa { hash: Some(_) }));
        assert_eq!(first("ssh-ed25519"), Algorithm::Ed25519);
        assert_eq!(first("ecdsa-sha2-nistp384").as_str(), "ecdsa-sha2-nistp384");
        // None is lost.
        let all = Preferred::DEFAULT.key.len();
        let key = HostKey {
            algorithm: "ssh-rsa".into(),
            fingerprint: String::new(),
        };
        assert_eq!(config(Some(&key), false).preferred.key.len(), all);
    }
}
