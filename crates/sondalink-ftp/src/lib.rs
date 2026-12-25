//! FTP and FTPS for SondaLink.

mod client;
mod connection;
mod error;
mod files;
mod listing;
mod text;
mod tls;

use async_trait::async_trait;
use sondalink_core::connect::{ConnectError, Connector, Context, Login};

pub use connection::Connection;

// The FTP library writes every command to its finest log, the one with the
// password too. This leaves that log out of the program, whatever a
// setting says.
const _: () = assert!((log::STATIC_MAX_LEVEL as usize) < (log::LevelFilter::Trace as usize));

/// Connects sessions over FTP, encrypted unless the session says no.
#[derive(Debug, Default)]
pub struct Ftp;

#[async_trait]
impl Connector for Ftp {
    async fn login(&self, context: &Context) -> Result<Login, ConnectError> {
        let connection = Connection::open(context).await?;
        Ok(Login {
            remembered: connection.remembered(),
            link: Box::new(connection),
        })
    }
}
