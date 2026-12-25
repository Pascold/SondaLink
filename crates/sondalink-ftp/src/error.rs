//! What goes wrong, in the words of the rest of the program.

use std::io;

use sondalink_core::connect::{ConnectError, ErrorKind};
use sondalink_core::files::{FileError, FileErrorKind};
use sondalink_core::reach::io_error;
use suppaftp::types::Response;
use suppaftp::{FtpError, Status};

/// Marks a data connection that did not come about, among the other
/// failures of the network. The connection for commands is still good.
#[derive(Debug, thiserror::Error)]
#[error("no data connection: {0}")]
pub(crate) struct NoData(pub io::Error);

fn is_no_data(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<NoData>())
}

/// A failure of one command.
#[derive(Debug)]
pub(crate) struct Fault {
    pub error: FileError,
    /// Nobody knows what the server would say next: the connection is of
    /// no more use.
    pub lost: Option<Box<ConnectError>>,
    /// The number of the answer, if there was one.
    pub code: u32,
}

impl Fault {
    pub fn lost(error: ConnectError) -> Self {
        Self {
            error: FileError::new(FileErrorKind::Closed, &error.detail),
            lost: Some(Box::new(error)),
            code: 0,
        }
    }

    pub fn new(kind: FileErrorKind, detail: impl ToString) -> Self {
        Self {
            error: FileError::new(kind, detail),
            lost: None,
            code: 0,
        }
    }

    /// The server did not answer in time.
    pub fn silent() -> Self {
        Self::lost(ConnectError::new(ErrorKind::TimedOut, "no answer in time"))
    }

    /// After a try to go on in the middle of a file: says so if the server
    /// only does whole files, as ProFTPD does with uploads by default.
    pub fn of_resuming(mut self) -> Self {
        let text = self.error.detail.to_lowercase();
        let says = ["restart", "append", "resum"];
        if self.lost.is_none() && says.iter().any(|word| text.contains(word)) {
            self.error.kind = FileErrorKind::Unsupported;
        }
        self
    }

    /// The server does not know the command.
    pub fn is_unknown_command(&self) -> bool {
        matches!(self.code, 202 | 500 | 501 | 502 | 504)
    }
}

/// The text of an answer. Its letters are only for the details.
pub(crate) fn text(response: &Response) -> String {
    String::from_utf8_lossy(&response.body).trim().to_owned()
}

/// Servers have one number for almost everything, and say the rest in
/// words.
fn kind(code: u32, text: &str) -> FileErrorKind {
    let text = text.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| text.contains(word));
    match code {
        202 | 500 | 501 | 502 | 504 => FileErrorKind::Unsupported,
        425 => FileErrorKind::NoData,
        452 | 552 => FileErrorKind::NoSpace,
        _ if says(&["quota", "no space", "disk full"]) => FileErrorKind::NoSpace,
        _ if says(&["not empty"]) => FileErrorKind::NotEmpty,
        _ if says(&["already exist", "file exists"]) => FileErrorKind::Exists,
        _ if says(&[
            "no such",
            "not found",
            "cannot find",
            "does not exist",
            "doesn't exist",
        ]) =>
        {
            FileErrorKind::NotFound
        }
        _ if says(&["not a directory"]) => FileErrorKind::NotAFolder,
        _ if says(&["denied", "not permitted", "not allowed", "read-only"]) => {
            FileErrorKind::Denied
        }
        _ => FileErrorKind::Refused,
    }
}

impl From<FtpError> for Fault {
    fn from(error: FtpError) -> Self {
        match error {
            FtpError::ConnectionError(error) if is_no_data(&error) => {
                Self::new(FileErrorKind::NoData, error)
            }
            // It was not sent: a line break, or letters the server cannot
            // have.
            FtpError::ConnectionError(error) if error.kind() == io::ErrorKind::InvalidInput => {
                Self::new(FileErrorKind::Name, error)
            }
            FtpError::ConnectionError(error) => Self::lost(io_error(&error)),
            FtpError::SecureError(error) => Self::lost(ConnectError::new(ErrorKind::Tls, error)),
            FtpError::UnexpectedResponse(response) => {
                let code = response.status.code();
                let text = text(&response);
                if response.status == Status::NotAvailable {
                    return Self::lost(ConnectError::new(ErrorKind::Closed, text));
                }
                Self {
                    code,
                    ..Self::new(kind(code, &text), text)
                }
            }
            FtpError::InvalidAddress(error) => Self::new(FileErrorKind::NoData, error),
            FtpError::BadResponse | FtpError::DataConnectionAlreadyOpen => {
                Self::lost(ConnectError::new(ErrorKind::Other, error))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fault(status: Status, body: &str) -> Fault {
        FtpError::UnexpectedResponse(Response::new(status, body.into())).into()
    }

    #[test]
    fn answers_say_what_went_wrong() {
        use FileErrorKind as Kind;
        for (body, kind) in [
            ("550 x: No such file or directory", Kind::NotFound),
            ("550 Permission denied.", Kind::Denied),
            ("550 Failed to change directory.", Kind::Refused),
            (
                "550 Can't remove directory: Directory not empty",
                Kind::NotEmpty,
            ),
            ("550 Create directory: File exists", Kind::Exists),
        ] {
            let fault = fault(Status::FileUnavailable, body);
            assert_eq!((fault.error.kind, &*fault.error.detail), (kind, body));
            assert!(fault.lost.is_none());
        }
        assert_eq!(
            fault(Status::ExceededStorage, "552 x").error.kind,
            Kind::NoSpace
        );
        assert!(fault(Status::BadCommand, "500 ?").is_unknown_command());
        assert!(fault(Status::NotAvailable, "421 bye").lost.is_some());
    }

    #[test]
    fn only_a_broken_connection_is_lost() {
        let io = |kind| Fault::from(FtpError::ConnectionError(io::Error::from(kind)));
        assert!(io(io::ErrorKind::ConnectionReset).lost.is_some());
        assert!(io(io::ErrorKind::InvalidInput).lost.is_none());
        let refused = NoData(io::ErrorKind::ConnectionRefused.into());
        let fault = Fault::from(FtpError::ConnectionError(io::Error::other(refused)));
        assert_eq!(fault.error.kind, FileErrorKind::NoData);
        assert!(fault.lost.is_none());
    }
}
