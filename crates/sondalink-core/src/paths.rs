//! Locations of everything SondaLink writes to disk.

use std::path::{Path, PathBuf};

/// Environment variable that overrides the data folder (useful for tests,
/// development and portable setups).
pub const HOME_ENV: &str = "SONDALINK_HOME";

/// All files live in one folder: `config.toml`, `known_hosts.toml`,
/// `window.toml`, `queue.json`, the folder `edits` and the logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    base: PathBuf,
}

impl AppPaths {
    pub fn new(base: impl Into<PathBuf>) -> Self {
        Self { base: base.into() }
    }

    /// `SONDALINK_HOME` if set, otherwise the platform config folder
    /// (`%APPDATA%\SondaLink\config`, `~/.config/sondalink`,
    /// `~/Library/Application Support/SondaLink`).
    pub fn detect() -> Option<Self> {
        if let Some(home) = std::env::var_os(HOME_ENV).filter(|v| !v.is_empty()) {
            return Some(Self::new(home));
        }
        directories::ProjectDirs::from("", "", crate::APP_NAME).map(|d| Self::new(d.config_dir()))
    }

    pub fn base(&self) -> &Path {
        &self.base
    }

    pub fn config_file(&self) -> PathBuf {
        self.base.join("config.toml")
    }

    /// Trusted servers, see [`crate::known_hosts`].
    pub fn known_hosts_file(&self) -> PathBuf {
        self.base.join("known_hosts.toml")
    }

    /// Window size and position, see [`crate::window::WindowState`].
    pub fn window_file(&self) -> PathBuf {
        self.base.join("window.toml")
    }

    /// The transfers that are not done yet, see [`crate::transfer`].
    pub fn queue_file(&self) -> PathBuf {
        self.base.join("queue.json")
    }

    /// Copies of files that are open in other programs, see
    /// [`crate::edit`].
    pub fn edits_folder(&self) -> PathBuf {
        self.base.join("edits")
    }

    /// The log of this run.
    pub fn log_file(&self) -> PathBuf {
        self.base.join("sondalink.log")
    }

    /// The log of the run before, so a crash can still be looked up after
    /// the next start.
    pub fn previous_log_file(&self) -> PathBuf {
        self.base.join("sondalink.old.log")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_live_in_the_base_folder() {
        let paths = AppPaths::new("/data");
        assert_eq!(paths.base(), Path::new("/data"));
        for file in [
            paths.config_file(),
            paths.known_hosts_file(),
            paths.window_file(),
            paths.queue_file(),
            paths.edits_folder(),
            paths.log_file(),
            paths.previous_log_file(),
        ] {
            assert_eq!(file.parent(), Some(Path::new("/data")));
        }
    }
}
