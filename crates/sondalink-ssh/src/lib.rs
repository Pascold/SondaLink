//! SSH for SondaLink: connections, logins, terminals, SFTP and tunnels.

mod connection;
mod greeting;
mod login;

use async_trait::async_trait;
use sondalink_core::connect::{ConnectError, Connector, Context, Tested};

pub use connection::Connection;

/// Connects sessions over SSH.
#[derive(Debug, Default)]
pub struct Ssh;

#[async_trait]
impl Connector for Ssh {
    async fn test(&self, context: &Context) -> Result<Tested, ConnectError> {
        let connection = Connection::open(context).await?;
        let tested = Tested {
            server: connection.server().clone(),
            remembered: connection.remembered(),
        };
        connection.close().await;
        Ok(tested)
    }
}
