//! Opening TCP connections, the same for every protocol.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::net::{TcpSocket, TcpStream};

use crate::connect::{ConnectError, ErrorKind};

/// How long one address of the server may take to answer.
const ADDRESS_LIMIT: Duration = Duration::from_secs(10);
/// What Windows may hold of the data sent. With its usual 64 KiB every
/// write waits for the other side, which cut uploads to a third. Other
/// systems choose a size that fits by themselves.
#[cfg(windows)]
const BULK_SEND_BUFFER: u32 = 4 * 1024 * 1024;

/// What a failure of the network means for the user.
pub fn io_error(error: &io::Error) -> ConnectError {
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

/// Connects to `address`. With `bulk` the connection is for much data.
pub async fn dial(address: SocketAddr, bulk: bool) -> io::Result<TcpStream> {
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
    let stream = tokio::time::timeout(ADDRESS_LIMIT, socket.connect(address))
        .await
        .unwrap_or_else(|error| Err(io::Error::new(io::ErrorKind::TimedOut, error)))?;
    if let Err(error) = stream.set_nodelay(true) {
        tracing::debug!("no TCP_NODELAY: {error}");
    }
    Ok(stream)
}

/// Opens a TCP connection to the first address of the host that answers.
pub async fn reach(host: &str, port: u16, bulk: bool) -> Result<TcpStream, ConnectError> {
    let lookup = tokio::net::lookup_host((host, port));
    let addresses: Vec<SocketAddr> = match tokio::time::timeout(ADDRESS_LIMIT, lookup).await {
        Ok(Ok(addresses)) => addresses.collect(),
        Ok(Err(error)) => return Err(ConnectError::new(ErrorKind::HostNotFound, error)),
        Err(error) => return Err(ConnectError::new(ErrorKind::TimedOut, error)),
    };
    let mut failure = ConnectError::new(ErrorKind::HostNotFound, "the name has no address");
    for address in addresses {
        failure = match dial(address, bulk).await {
            Ok(stream) => return Ok(stream),
            Err(error) => {
                let mut error = io_error(&error);
                error.detail = format!("{address}: {}", error.detail);
                error
            }
        };
    }
    Err(failure)
}
