//! Reaching a server and checking its key.

use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use russh::client::{self, DisconnectReason, Handle};
use russh::keys::{Algorithm, HashAlg, PublicKeyOrCertificate};
use russh::Preferred;
use sondalink_core::connect::{
    clean, ConnectError, Context, ErrorKind, Question, ServerInfo, Step,
};
use sondalink_core::files::RemoteFs;
use sondalink_core::known_hosts::HostKey;
use sondalink_core::terminal::{Link, Shell, Size};
use tokio::net::{TcpSocket, TcpStream};
use tokio::sync::watch;

use crate::greeting::Greeted;

/// How long one address of the server may take to answer.
const ADDRESS_LIMIT: Duration = Duration::from_secs(10);
/// How long the key exchange may take.
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(20);
/// Keeps idle connections open through firewalls that drop quiet ones.
const KEEPALIVE: Duration = Duration::from_secs(30);

/// Output the server may send before it is read. Less than the default of
/// the library, so little of it comes after a Ctrl+C.
const WINDOW: u32 = 512 * 1024;
/// The same for a connection that only carries files. With a delay of
/// 50 ms it allows about 160 MB/s.
const BULK_WINDOW: u32 = 8 * 1024 * 1024;
/// What Windows may hold of the data sent. With its usual 64 KiB every
/// write waits for the other side, which cut uploads to a third. Other
/// systems choose a size that fits by themselves.
#[cfg(windows)]
const BULK_SEND_BUFFER: u32 = 4 * 1024 * 1024;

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

fn io_error(error: &io::Error) -> ConnectError {
    use io::ErrorKind as Io;
    let kind = match error.kind() {
        Io::ConnectionRefused => ErrorKind::ConnectionRefused,
        Io::TimedOut => ErrorKind::TimedOut,
        Io::NetworkUnreachable | Io::HostUnreachable => ErrorKind::Unreachable,
        Io::ConnectionReset | Io::ConnectionAborted | Io::BrokenPipe | Io::UnexpectedEof => {
            ErrorKind::Closed
        }
        _ => ErrorKind::Other,
    };
    ConnectError::new(kind, error)
}

pub(crate) fn ssh_error(error: &russh::Error) -> ConnectError {
    use russh::Error as Ssh;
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

async fn dial(address: SocketAddr, bulk: bool) -> io::Result<TcpStream> {
    let socket = match address {
        SocketAddr::V4(_) => TcpSocket::new_v4()?,
        SocketAddr::V6(_) => TcpSocket::new_v6()?,
    };
    #[cfg(windows)]
    if bulk {
        if let Err(error) = socket.set_send_buffer_size(BULK_SEND_BUFFER) {
            tracing::debug!("no larger send buffer: {error}");
        }
    }
    #[cfg(not(windows))]
    let _ = bulk;
    socket.connect(address).await
}

/// Opens a TCP connection to the first address of the host that answers.
async fn reach(host: &str, port: u16, bulk: bool) -> Result<TcpStream, ConnectError> {
    let lookup = tokio::net::lookup_host((host, port));
    let addresses: Vec<SocketAddr> = match tokio::time::timeout(ADDRESS_LIMIT, lookup).await {
        Ok(Ok(addresses)) => addresses.collect(),
        Ok(Err(error)) => return Err(ConnectError::new(ErrorKind::HostNotFound, error)),
        Err(error) => return Err(ConnectError::new(ErrorKind::TimedOut, error)),
    };
    let mut failure = ConnectError::new(ErrorKind::HostNotFound, "the name has no address");
    for address in addresses {
        failure = match tokio::time::timeout(ADDRESS_LIMIT, dial(address, bulk)).await {
            Ok(Ok(stream)) => {
                if let Err(error) = stream.set_nodelay(true) {
                    tracing::debug!("no TCP_NODELAY: {error}");
                }
                return Ok(stream);
            }
            Ok(Err(error)) => {
                let mut error = io_error(&error);
                error.detail = format!("{address}: {}", error.detail);
                error
            }
            Err(error) => ConnectError::new(ErrorKind::TimedOut, format!("{address}: {error}")),
        };
    }
    Err(failure)
}

/// Connects and exchanges keys; only a server with the `trusted` key gets
/// past that. Also returns what was seen of the server.
async fn handshake(
    context: &Context,
    trusted: Option<HostKey>,
) -> Result<(Result<(Handle<Client>, Ending), russh::Error>, Seen), ConnectError> {
    let session = &context.session;
    let stream = reach(&session.host, session.port, context.bulk).await?;
    let (stream, greeting) = Greeted::new(stream);
    let seen = Arc::new(Mutex::new(Seen::default()));
    let config = config(trusted.as_ref(), context.bulk);
    let ending = Ending::default();
    let client = Client {
        trusted,
        seen: seen.clone(),
        ending: ending.clone(),
    };
    let connecting = client::connect_stream(config, stream, client);
    let result = tokio::time::timeout(HANDSHAKE_LIMIT, connecting)
        .await
        .unwrap_or(Err(russh::Error::ConnectionTimeout));
    if let (Err(_), Some(line)) = (&result, greeting.of_another_protocol()) {
        return Err(ConnectError::new(ErrorKind::NotSsh, line));
    }
    let seen = std::mem::take(&mut *seen.lock().unwrap_or_else(PoisonError::into_inner));
    Ok((result.map(|handle| (handle, ending)), seen))
}

/// A connection that is logged in.
pub struct Connection {
    handle: Handle<Client>,
    ending: Ending,
    server: ServerInfo,
    remembered: bool,
}

impl Connection {
    /// Connects, asks about an unknown key and logs in.
    pub async fn open(context: &Context) -> Result<Self, ConnectError> {
        context.user.step(Step::Connecting);
        let known = context.known_key().await?;
        let (result, seen) = handshake(context, known.clone()).await?;
        let ((mut handle, ending), seen) = match (result, seen.key, known) {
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
                match handshake(context, Some(shown.clone())).await? {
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
            handle,
            ending,
            server: ServerInfo {
                software: seen.software,
                host_key,
            },
            remembered,
        })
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

    async fn close(&self) {
        let goodbye = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "en");
        // The answer does not matter, and a dead server gives none.
        let _ = tokio::time::timeout(Duration::from_secs(2), goodbye).await;
    }
}

fn changed(known: HostKey, shown: HostKey) -> ConnectError {
    let detail = format!(
        "{} {} instead of {} {}",
        shown.algorithm, shown.fingerprint, known.algorithm, known.fingerprint
    );
    ConnectError::new(ErrorKind::HostKeyChanged { known, shown }, detail)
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
