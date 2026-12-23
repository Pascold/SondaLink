//! The core of SondaLink: everything that is neither user interface nor a
//! network protocol. The protocols live in crates of their own, which
//! depend on this one.

/// Name of the application, as shown to the user.
pub const APP_NAME: &str = "SondaLink";

/// The version SondaLink is built as.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
