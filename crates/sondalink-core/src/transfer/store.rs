//! The file of the queue. It has names, sizes and servers, but never a
//! password.

use std::fs::File;
use std::io;
use std::path::PathBuf;

use super::queue::{Queue, Saved};
use crate::private;

/// The file, and a lock that keeps a second SondaLink away from it.
pub struct Store {
    file: PathBuf,
    /// Held while this is open; the system lets go of it after a crash.
    _lock: File,
}

impl Store {
    /// Blocks. Fails if another SondaLink has the file.
    pub fn open(file: PathBuf) -> io::Result<(Self, Queue)> {
        if let Some(folder) = file.parent() {
            private::create_dir_all(folder)?;
        }
        let lock = private::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(file.with_extension("lock"))?;
        lock.try_lock().map_err(io::Error::from)?;
        let queue = match std::fs::read(&file) {
            Ok(text) => match serde_json::from_slice::<Saved>(&text) {
                Ok(saved) => Queue::load(saved).ok_or_else(|| {
                    // It must not be overwritten.
                    io::Error::other("the queue is from a newer SondaLink")
                })?,
                Err(error) => {
                    tracing::error!("the queue cannot be read: {error}");
                    std::fs::rename(&file, file.with_extension("broken.json"))?;
                    Queue::default()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Queue::default(),
            Err(error) => return Err(error),
        };
        Ok((Self { file, _lock: lock }, queue))
    }

    pub fn write(&self, saved: &Saved) -> io::Result<()> {
        private::write(&self.file, &serde_json::to_vec(saved)?)
    }
}
