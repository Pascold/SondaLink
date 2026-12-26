//! The core of SondaLink: everything that is neither user interface nor a
//! network protocol. The protocols live in crates of their own, which
//! depend on this one.

pub mod config;
pub mod connect;
pub mod edit;
pub mod files;
pub mod i18n;
pub mod import;
pub mod known_hosts;
pub mod log;
pub mod paths;
pub mod private;
pub mod reach;
pub mod secrets;
pub mod session;
pub mod terminal;
pub mod transfer;
pub mod tunnel;
pub mod update;
pub mod window;
pub mod worker;

/// Name of the application, as shown to the user.
pub const APP_NAME: &str = "SondaLink";

/// The version SondaLink is built as.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Who made SondaLink, for the About window.
pub const AUTHOR: &str = "Pascal Walski (Pascold)";

/// Project page.
pub const REPOSITORY_URL: &str = env!("CARGO_PKG_REPOSITORY");
