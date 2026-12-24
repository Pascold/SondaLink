//! The program log: a file in the data folder with the warnings of this
//! run, for bug reports. Passwords never get into it.

use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::Path;

use crate::paths::AppPaths;
use crate::private;

/// The most the window shows of a log; the end is what matters.
pub const TAIL_BYTES: u64 = 128 * 1024;

/// Keeps the log of the run before and starts a new one.
pub fn start(paths: &AppPaths) -> io::Result<File> {
    private::create_dir_all(paths.base())?;
    // Without an old log there is nothing to keep, and a log that cannot be
    // kept must not stop the program.
    let _ = std::fs::rename(paths.log_file(), paths.previous_log_file());
    // Appending keeps the lines of two SondaLinks with one folder apart.
    let file = private::options()
        .append(true)
        .create(true)
        .open(paths.log_file())?;
    let _ = private::restrict(&paths.log_file());
    Ok(file)
}

/// The end of a log file, from the start of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tail {
    pub text: String,
    /// The file has more before this.
    pub cut: bool,
}

/// Reads at most `limit` bytes from the end of the file. One that does not
/// exist is empty.
pub fn tail(path: &Path, limit: u64) -> io::Result<Tail> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Tail {
                text: String::new(),
                cut: false,
            })
        }
        Err(error) => return Err(error),
    };
    let start = file.metadata()?.len().saturating_sub(limit);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let text = match text.split_once('\n') {
        Some((_, rest)) if start > 0 => rest.to_owned(),
        _ => text.into_owned(),
    };
    Ok(Tail {
        text,
        cut: start > 0,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    #[test]
    fn the_log_of_the_run_before_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path().join("new"));
        for run in ["first", "second", "third"] {
            start(&paths).unwrap().write_all(run.as_bytes()).unwrap();
        }
        let read = |path| std::fs::read_to_string(path).unwrap();
        assert_eq!(read(paths.log_file()), "third");
        assert_eq!(read(paths.previous_log_file()), "second");
    }

    #[test]
    fn the_tail_starts_with_a_whole_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.log");
        assert_eq!(tail(&path, 10).unwrap().text, "");
        std::fs::write(&path, "zażółć\nsecond\nthird\n").unwrap();
        let all = tail(&path, 1000).unwrap();
        assert_eq!((all.text.lines().count(), all.cut), (3, false));
        let end = tail(&path, 10).unwrap();
        assert_eq!((end.text.as_str(), end.cut), ("third\n", true));
        // Cut inside a letter of more than one byte.
        for limit in 15..23 {
            assert_eq!(tail(&path, limit).unwrap().text, "second\nthird\n");
        }
    }
}
