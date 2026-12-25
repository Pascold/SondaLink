//! Ports the server listens on for tunnels, and what comes through them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use russh::client::{Handle, Msg};
use russh::ChannelStream;
use sondalink_core::connect::{ConnectError, ErrorKind};
use sondalink_core::tunnel::{RemoteListener, Stream};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::connection::{ssh_error, Client};

/// How long the server may take to open a port.
const LIMIT: Duration = Duration::from_secs(20);
/// How long one that is stopped may take to give its port back.
const GIVING_BACK: Duration = Duration::from_secs(3);
/// Connections that wait to be taken; more are refused.
const WAITING: usize = 128;

type Sender = mpsc::Sender<ChannelStream<Msg>>;
/// An address and a port of the server.
type Place = (String, u32);

/// Who takes the connections of a port. Those of others were not asked
/// for, and a server could use them to get into this computer.
#[derive(Clone, Default)]
pub(crate) struct Ports(Arc<Mutex<HashMap<Place, Sender>>>);

impl Ports {
    fn all(&self) -> MutexGuard<'_, HashMap<Place, Sender>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// False if someone has it already.
    fn take(&self, place: &Place, sender: &Sender) -> bool {
        let mut all = self.all();
        let free = !all.contains_key(place);
        if free {
            all.insert(place.clone(), sender.clone());
        }
        free
    }

    /// A place for one more connection that came to `port`; `None` if
    /// nobody takes it.
    pub fn place(&self, address: &str, port: u32) -> Option<mpsc::OwnedPermit<ChannelStream<Msg>>> {
        let sender = {
            let all = self.all();
            let exact = all.get(&(address.to_owned(), port));
            // Some servers name the address in another way.
            let only = || {
                let mut same = all.iter().filter(|((_, p), _)| *p == port);
                same.next().filter(|_| same.next().is_none())
            };
            exact.or_else(|| only().map(|(_, sender)| sender))?.clone()
        };
        sender.try_reserve_owned().ok()
    }
}

struct Listener {
    handle: Arc<Handle<Client>>,
    ports: Ports,
    place: Place,
    streams: mpsc::Receiver<ChannelStream<Msg>>,
    /// The server listens, or may do so.
    open: bool,
}

/// Asks the server to listen on `host` and `port`.
pub(crate) async fn listen(
    handle: &Arc<Handle<Client>>,
    ports: &Ports,
    host: &str,
    port: u16,
) -> Result<Box<dyn RemoteListener>, ConnectError> {
    let place: Place = (host.to_owned(), port.into());
    let (sender, streams) = mpsc::channel(WAITING);
    let until = Instant::now() + GIVING_BACK;
    // Before it is asked for, as connections may come at once.
    while !ports.take(&place, &sender) {
        if Instant::now() > until {
            let detail = "another tunnel has this port";
            return Err(ConnectError::new(ErrorKind::ListenRefused, detail));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut listener = Listener {
        handle: handle.clone(),
        ports: ports.clone(),
        place,
        streams,
        open: true,
    };
    let asked = handle.tcpip_forward(host, port.into());
    match tokio::time::timeout(LIMIT, asked).await {
        Ok(Ok(_)) => Ok(Box::new(listener)),
        Ok(Err(error @ russh::Error::RequestDenied)) => {
            listener.open = false;
            Err(ConnectError::new(ErrorKind::ListenRefused, error))
        }
        Ok(Err(error)) => Err(ssh_error(&error)),
        Err(error) => Err(ConnectError::new(ErrorKind::TimedOut, error)),
    }
}

#[async_trait]
impl RemoteListener for Listener {
    async fn accept(&mut self) -> Option<Box<dyn Stream>> {
        let stream = self.streams.recv().await?;
        Some(Box::new(stream))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let (ports, place) = (self.ports.clone(), self.place.clone());
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) if self.open => {
                let handle = self.handle.clone();
                runtime.spawn(async move {
                    let (host, port) = place.clone();
                    if let Err(error) = handle.cancel_tcpip_forward(host, port).await {
                        tracing::debug!("a port was not given back: {error}");
                    }
                    // Not before, or this would end a new tunnel there.
                    ports.all().remove(&place);
                });
            }
            _ => {
                ports.all().remove(&place);
            }
        }
    }
}
