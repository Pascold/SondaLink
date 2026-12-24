//! User settings: model, defaults and persistence.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Current schema version of `config.toml`.
pub const CONFIG_VERSION: u32 = 1;

const FILE_HEADER: &str = "\
# SondaLink configuration.
# Passwords are never stored here; they live in the system password store.

";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("invalid configuration file: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("cannot serialize configuration: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error(
        "configuration version {0} is newer than this SondaLink supports ({CONFIG_VERSION}); \
         please update SondaLink"
    )]
    TooNew(i64),
}

/// UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    En,
    Pl,
}

impl Language {
    /// Language matching a BCP 47 locale such as `pl-PL`, English otherwise.
    pub fn from_locale(locale: &str) -> Language {
        let language = locale.split(['-', '_', '.']).next().unwrap_or_default();
        if language.eq_ignore_ascii_case("pl") {
            Language::Pl
        } else {
            Language::En
        }
    }
}

/// UI colour theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Dark,
    Light,
    /// Follow the operating system.
    #[default]
    System,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub config_version: u32,
    /// `None` means "follow the system language".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<Language>,
    pub theme: Theme,
    /// Keyboard shortcuts changed from their defaults: the id of a command
    /// and its keys, such as `"tab.new" = "mod+shift+n"`. Empty keys mean
    /// the command has no shortcut.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub shortcuts: BTreeMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            config_version: CONFIG_VERSION,
            language: None,
            theme: Theme::default(),
            shortcuts: BTreeMap::new(),
        }
    }
}

/// True if `id` and `keys` can be a changed shortcut: an id such as
/// `tab.new` and keys such as `mod+shift+n` or none. The web view knows the
/// commands; this only keeps odd text out of the file.
pub fn valid_shortcut(id: &str, keys: &str) -> bool {
    let id_ok = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_');
    id_ok && keys.chars().count() <= 40 && !keys.chars().any(char::is_control)
}

impl AppConfig {
    /// Parses a configuration file. Missing keys get their defaults and
    /// unknown keys are dropped, so older and newer files keep working.
    pub fn from_toml(text: &str) -> Result<Self, ConfigError> {
        let table: toml::Table = toml::from_str(text)?;
        let version = table
            .get("config_version")
            .and_then(toml::Value::as_integer)
            .unwrap_or(0);
        if version > i64::from(CONFIG_VERSION) {
            return Err(ConfigError::TooNew(version));
        }
        let mut config: AppConfig = table.try_into()?;
        config.config_version = CONFIG_VERSION;
        Ok(config)
    }

    pub fn to_toml(&self) -> Result<String, ConfigError> {
        Ok(format!("{FILE_HEADER}{}", toml::to_string_pretty(self)?))
    }

    /// Loads the configuration, returning defaults if the file does not
    /// exist.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(ConfigError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    /// Saves the configuration so that a crash leaves the old or the new
    /// file, never half of one.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        write(path, &self.to_toml()?)
    }
}

/// Why the settings could not be read; the defaults are used instead.
#[derive(Debug)]
pub struct LoadProblem {
    pub error: ConfigError,
    /// Where the unreadable file was copied to. Without a copy, saving
    /// settings would lose the file for good and must not happen.
    pub backup: Option<PathBuf>,
}

/// Loads `config.toml`. A file that cannot be read (or is too new) is
/// copied to `config.toml.bak` and the defaults are used.
pub fn load_or_default(path: &Path) -> (AppConfig, Option<LoadProblem>) {
    match AppConfig::load(path) {
        Ok(config) => (config, None),
        Err(error) => {
            tracing::error!("cannot read {}: {error}", path.display());
            let backup = back_up(path)
                .map_err(|e| tracing::error!("cannot copy the settings: {e}"))
                .ok();
            (AppConfig::default(), Some(LoadProblem { error, backup }))
        }
    }
}

fn back_up(path: &Path) -> io::Result<PathBuf> {
    let backup = path.with_extension("toml.bak");
    std::fs::copy(path, &backup)?;
    crate::private::restrict(&backup)?;
    Ok(backup)
}

/// Writes a file of the data folder, see [`crate::private::write`].
pub(crate) fn write(path: &Path, text: &str) -> Result<(), ConfigError> {
    crate::private::write(path, text.as_bytes()).map_err(|source| ConfigError::Io {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_read_as_they_were_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert_eq!(AppConfig::load(&path).unwrap(), AppConfig::default());
        let config = AppConfig {
            language: Some(Language::Pl),
            theme: Theme::Light,
            shortcuts: BTreeMap::from([("tab.new".into(), "mod+shift+n".into())]),
            ..Default::default()
        };
        config.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap(), config);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# SondaLink configuration."), "{text}");
    }

    #[test]
    fn missing_and_unknown_keys_are_fine() {
        let config = AppConfig::from_toml("theme = 'dark'\nfuture = true").unwrap();
        assert_eq!(config.theme, Theme::Dark);
        assert_eq!(config.language, None);
        assert_eq!(config.config_version, CONFIG_VERSION);
    }

    #[test]
    fn an_unreadable_file_is_kept_as_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let contents: [&[u8]; 4] = [
            b"theme = ",
            b"theme = 'blue'",
            b"config_version = 99",
            b"theme = '\xff'",
        ];
        for broken in contents {
            std::fs::write(&path, broken).unwrap();
            let (config, problem) = load_or_default(&path);
            assert_eq!(config, AppConfig::default());
            let backup = problem.unwrap().backup.unwrap();
            assert_eq!(std::fs::read(&backup).unwrap(), broken);
            assert_eq!(std::fs::read(&path).unwrap(), broken);
        }
    }

    #[test]
    fn a_file_that_cannot_be_copied_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        // A folder cannot be read, nor copied as a file.
        let path = dir.path().join("config.toml");
        std::fs::create_dir(&path).unwrap();
        let (_, problem) = load_or_default(&path);
        assert!(problem.unwrap().backup.is_none());
    }

    #[test]
    fn shortcuts_with_odd_text_are_refused() {
        assert!(valid_shortcut("tab.new", "mod+shift+t"));
        assert!(valid_shortcut("tab.new", ""));
        assert!(!valid_shortcut("", "f1"));
        assert!(!valid_shortcut("Tab new", "f1"));
        assert!(!valid_shortcut("tab.new", "a\nb"));
        assert!(!valid_shortcut("tab.new", &"x".repeat(41)));
    }

    #[test]
    fn languages_of_locales() {
        for polish in ["pl", "pl-PL", "PL_pl.UTF-8"] {
            assert_eq!(Language::from_locale(polish), Language::Pl);
        }
        for other in ["en-US", "de", "", "plt"] {
            assert_eq!(Language::from_locale(other), Language::En);
        }
    }
}
