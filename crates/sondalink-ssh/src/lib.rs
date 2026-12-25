//! SSH for SondaLink: connections, logins, terminals, SFTP and tunnels.

mod connection;
mod flow;
mod greeting;
mod login;
mod ports;
mod sftp;
mod shell;

use async_trait::async_trait;
use sondalink_core::connect::{ConnectError, Connector, Context, Login};

pub use connection::Connection;

/// Connects sessions over SSH.
#[derive(Debug, Default)]
pub struct Ssh;

#[async_trait]
impl Connector for Ssh {
    async fn login(&self, context: &Context) -> Result<Login, ConnectError> {
        let connection = Connection::open(context).await?;
        Ok(Login {
            remembered: connection.remembered(),
            link: Box::new(connection),
        })
    }
}
