//! Tunnels: ports that lead through a server. The protocol only opens
//! streams (see [`Link`]); listening, SOCKS5 and copying are here.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::connect::{ConnectError, ErrorKind};
use crate::reach::reach;
use crate::session::{Tunnel, TunnelKind};
use crate::terminal::Link;

/// The window hears about connections in a tunnel this often at most.
const TICK: Duration = Duration::from_millis(500);
/// How long a program may take to say where it wants to go.
const GREETING_LIMIT: Duration = Duration::from_secs(20);
/// More connections wait until others end.
const MOST_CONNECTIONS: usize = 1000;
/// What is read at once in each direction.
const PIECE: usize = 32 * 1024;

/// A connection in a tunnel.
pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// A port the server listens on. Dropping it gives the port back.
#[async_trait]
pub trait RemoteListener: Send {
    /// The next connection; `None` once there will be no more. May be
    /// given up while it waits, without losing any.
    async fn accept(&mut self) -> Option<Box<dyn Stream>>;
}

/// How a tunnel is doing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Traffic {
    /// Connections in it now.
    pub open: usize,
    /// Why the last one did not get through; gone once one does.
    pub trouble: Option<ConnectError>,
}

enum Listener {
    Here(TcpListener),
    There(Box<dyn RemoteListener>),
}

/// A tunnel whose port is open.
pub(crate) struct Open {
    listener: Listener,
    tunnel: Arc<Tunnel>,
}

/// Why the port `tunnel` wants is not to be had.
fn listen_error(error: &io::Error) -> ConnectError {
    let kind = match error.kind() {
        io::ErrorKind::AddrInUse => ErrorKind::PortTaken,
        io::ErrorKind::PermissionDenied => ErrorKind::PortDenied,
        io::ErrorKind::AddrNotAvailable => ErrorKind::ListenAddress,
        _ => ErrorKind::Other,
    };
    ConnectError::new(kind, error)
}

/// Opens the port of `tunnel`, here or on the server.
pub(crate) async fn open(link: &dyn Link, tunnel: Tunnel) -> Result<Open, ConnectError> {
    let (host, port) = (&*tunnel.listen, tunnel.port);
    let listener = match tunnel.kind {
        TunnelKind::Local | TunnelKind::Socks => {
            let bound = TcpListener::bind((host, port)).await;
            Listener::Here(bound.map_err(|error| listen_error(&error))?)
        }
        TunnelKind::Remote => Listener::There(link.listen(host, port).await?),
    };
    Ok(Open {
        listener,
        tunnel: Arc::new(tunnel),
    })
}

impl Listener {
    async fn accept(&mut self) -> Option<Box<dyn Stream>> {
        match self {
            Listener::Here(listener) => loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        if let Err(error) = stream.set_nodelay(true) {
                            tracing::debug!("no TCP_NODELAY: {error}");
                        }
                        return Some(Box::new(stream));
                    }
                    Err(error) => {
                        // Such as too many open files, or a program that
                        // gave up already.
                        tracing::debug!("tunnel: {error}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            },
            Listener::There(listener) => listener.accept().await,
        }
    }
}

impl Open {
    /// Lets connections through until the server is gone, and says why.
    pub async fn run(mut self, link: Arc<dyn Link>, tell: impl Fn(Traffic)) -> ConnectError {
        let (reached, mut ways) = tokio::sync::mpsc::unbounded_channel();
        let mut tasks = JoinSet::new();
        let mut traffic = Traffic::default();
        let mut told = Traffic::default();
        let mut due = Instant::now();
        let gone = {
            let link = link.clone();
            async move { link.closed().await }
        };
        tokio::pin!(gone);
        loop {
            traffic.open = tasks.len();
            let changed = traffic != told;
            tokio::select! {
                error = &mut gone => return error,
                stream = self.listener.accept(), if tasks.len() < MOST_CONNECTIONS => {
                    let Some(stream) = stream else {
                        // The port is closed; the reason follows, if it is
                        // the connection.
                        let ended = tokio::time::timeout(TICK, &mut gone).await;
                        return ended.unwrap_or_else(|_| {
                            ConnectError::new(ErrorKind::Closed, "the port was closed")
                        });
                    };
                    let (link, tunnel) = (link.clone(), self.tunnel.clone());
                    let reached = reached.clone();
                    tasks.spawn(async move {
                        let reached = move |result| {
                            let _ = reached.send(result);
                        };
                        if let Err(error) = carry(&*link, &tunnel, stream, reached).await {
                            tracing::debug!("tunnel: {error}");
                        }
                    });
                }
                Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
                Some(result) = ways.recv() => {
                    if let Err(error) = &result {
                        tracing::info!("tunnel: {error}");
                    }
                    traffic.trouble = result.err();
                }
                () = tokio::time::sleep_until(due), if changed => {
                    tell(traffic.clone());
                    told.clone_from(&traffic);
                    due = Instant::now() + TICK;
                }
            }
        }
    }
}

/// Carries one connection from its start to its end. `reached` hears
/// whether the other end was found.
async fn carry(
    link: &dyn Link,
    tunnel: &Tunnel,
    mut near: Box<dyn Stream>,
    reached: impl FnOnce(Result<(), ConnectError>),
) -> io::Result<()> {
    let far: Result<Box<dyn Stream>, ConnectError> = match tunnel.kind {
        TunnelKind::Local => link.dial(&tunnel.host, tunnel.host_port).await,
        TunnelKind::Remote => {
            let found = reach(&tunnel.host, tunnel.host_port, false).await;
            found.map(|stream| Box::new(stream) as Box<dyn Stream>)
        }
        TunnelKind::Socks => {
            let wanted = tokio::time::timeout(GREETING_LIMIT, socks::wanted(&mut near));
            let (host, port) = wanted.await??;
            let far = link.dial(&host, port).await;
            socks::answer(&mut near, far.is_ok()).await?;
            // The place is the program's choice, so it helps to name it.
            far.map_err(|mut error| {
                error.detail = format!("{host}:{port}: {}", error.detail);
                error
            })
        }
    };
    let mut far = match far {
        Ok(far) => far,
        Err(error) => {
            reached(Err(error));
            return Ok(());
        }
    };
    reached(Ok(()));
    tokio::io::copy_bidirectional_with_sizes(&mut near, &mut far, PIECE, PIECE).await?;
    Ok(())
}

/// The server's side of SOCKS5 (RFC 1928): connections without a login.
mod socks {
    use super::*;

    const VERSION: u8 = 5;
    const NO_LOGIN: u8 = 0;
    const NO_METHOD: u8 = 0xff;
    const CONNECT: u8 = 1;
    const DONE: u8 = 0;
    const FAILED: u8 = 1;
    const UNKNOWN_COMMAND: u8 = 7;
    const UNKNOWN_ADDRESS: u8 = 8;

    fn odd(text: &'static str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, text)
    }

    async fn reply(stream: &mut (impl Stream + ?Sized), code: u8) -> io::Result<()> {
        // The address it speaks of is of no use to anyone.
        let reply = [VERSION, code, 0, 1, 0, 0, 0, 0, 0, 0];
        stream.write_all(&reply).await?;
        stream.flush().await
    }

    /// Where the program wants to go. Names are left to the server, so
    /// nothing here looks them up.
    pub async fn wanted(stream: &mut (impl Stream + ?Sized)) -> io::Result<(String, u16)> {
        if stream.read_u8().await? != VERSION {
            return Err(odd("not SOCKS5"));
        }
        let mut methods = vec![0; stream.read_u8().await?.into()];
        stream.read_exact(&mut methods).await?;
        let method = match methods.contains(&NO_LOGIN) {
            true => NO_LOGIN,
            false => NO_METHOD,
        };
        stream.write_all(&[VERSION, method]).await?;
        stream.flush().await?;
        if method == NO_METHOD {
            return Err(odd("the program insists on a login"));
        }
        let [version, command, _, address] = {
            let mut head = [0; 4];
            stream.read_exact(&mut head).await?;
            head
        };
        if version != VERSION {
            return Err(odd("not SOCKS5"));
        }
        let host = match address {
            1 => {
                let mut bytes = [0; 4];
                stream.read_exact(&mut bytes).await?;
                Ipv4Addr::from(bytes).to_string()
            }
            3 => {
                let mut name = vec![0; stream.read_u8().await?.into()];
                stream.read_exact(&mut name).await?;
                match String::from_utf8(name) {
                    Ok(name) if !name.is_empty() && !name.contains(char::is_control) => name,
                    _ => {
                        reply(stream, UNKNOWN_ADDRESS).await?;
                        return Err(odd("not the name of a host"));
                    }
                }
            }
            4 => {
                let mut bytes = [0; 16];
                stream.read_exact(&mut bytes).await?;
                Ipv6Addr::from(bytes).to_string()
            }
            _ => {
                reply(stream, UNKNOWN_ADDRESS).await?;
                return Err(odd("an unknown kind of address"));
            }
        };
        let port = stream.read_u16().await?;
        if command != CONNECT {
            reply(stream, UNKNOWN_COMMAND).await?;
            return Err(odd("only connections are supported"));
        }
        Ok((host, port))
    }

    pub async fn answer(stream: &mut (impl Stream + ?Sized), done: bool) -> io::Result<()> {
        reply(stream, if done { DONE } else { FAILED }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a program that sends `data` is asked to be taken to, and what
    /// it hears.
    async fn socks(data: &[u8]) -> (io::Result<(String, u16)>, Vec<u8>) {
        let (mut program, mut proxy) = tokio::io::duplex(1024);
        program.write_all(data).await.unwrap();
        program.shutdown().await.unwrap();
        let wanted = socks::wanted(&mut proxy).await;
        drop(proxy);
        let mut heard = Vec::new();
        program.read_to_end(&mut heard).await.unwrap();
        (wanted, heard)
    }

    #[tokio::test]
    async fn programs_say_where_they_want_to_go() {
        let name = b"\x05\x02\x00\x02\x05\x01\x00\x03\x07example\x01\xbb";
        let (wanted, heard) = socks(name).await;
        assert_eq!(wanted.unwrap(), ("example".into(), 443));
        assert_eq!(heard, b"\x05\x00");
        let (wanted, _) = socks(b"\x05\x01\x00\x05\x01\x00\x01\x0a\x00\x00\x02\x00\x50").await;
        assert_eq!(wanted.unwrap(), ("10.0.0.2".into(), 80));
        let mut six = b"\x05\x01\x00\x05\x01\x00\x04".to_vec();
        six.extend(Ipv6Addr::LOCALHOST.octets());
        six.extend([0, 80]);
        assert_eq!(socks(&six).await.0.unwrap(), ("::1".into(), 80));
    }

    #[tokio::test]
    async fn odd_programs_are_refused() {
        for (data, heard) in [
            // A web browser that takes it for a proxy of another kind.
            (&b"CONNECT example:443 HTTP/1.1\r\n"[..], &b""[..]),
            // Only a login.
            (b"\x05\x01\x02", b"\x05\xff"),
            // It wants to listen.
            (
                b"\x05\x01\x00\x05\x02\x00\x01\x00\x00\x00\x00\x00\x00",
                b"\x05\x00\x05\x07\x00\x01\x00\x00\x00\x00\x00\x00",
            ),
            // A name that is none.
            (
                b"\x05\x01\x00\x05\x01\x00\x03\x02a\n\x00\x50",
                b"\x05\x00\x05\x08\x00\x01\x00\x00\x00\x00\x00\x00",
            ),
            // It hangs up.
            (b"\x05\x01\x00\x05\x01", b"\x05\x00"),
        ] {
            let (wanted, said) = socks(data).await;
            assert!(wanted.is_err(), "{data:?}");
            assert_eq!(said, heard, "{data:?}");
        }
    }
}
