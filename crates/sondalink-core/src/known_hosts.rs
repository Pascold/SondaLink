//! The keys of the servers the user trusts, in `known_hosts.toml`. They
//! belong to an address, not to a session: a transfer and a terminal of the
//! same server trust the same key.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::ConfigError;

const FILE_HEADER: &str = "\
# Servers SondaLink trusts, with the fingerprints of their keys.

";

/// The key an SSH server shows, or the certificate of an FTP server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostKey {
    /// Such as `ssh-ed25519`, or `X.509` for a certificate.
    pub algorithm: String,
    /// `SHA256:…`, as `ssh-keygen -l` shows it.
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KnownHost {
    host: String,
    port: u16,
    #[serde(flatten)]
    key: HostKey,
}

impl KnownHost {
    fn is(&self, host: &str, port: u16) -> bool {
        self.port == port && self.host.eq_ignore_ascii_case(host)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownHosts {
    #[serde(default)]
    hosts: Vec<KnownHost>,
}

impl KnownHosts {
    /// Reads the file; none yet means no server is trusted. A file that
    /// cannot be read is an error and never an empty list: a changed key
    /// would look like the one of a new server.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(toml::from_str(&text)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(ConfigError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        crate::config::write(
            path,
            &format!("{FILE_HEADER}{}", toml::to_string_pretty(self)?),
        )
    }

    /// The trusted key of `host:port`.
    pub fn key(&self, host: &str, port: u16) -> Option<&HostKey> {
        self.hosts
            .iter()
            .find(|known| known.is(host, port))
            .map(|known| &known.key)
    }

    /// Trusts `key` for `host:port`, instead of the key before.
    pub fn trust(&mut self, host: &str, port: u16, key: HostKey) {
        self.forget(host, port);
        self.hosts.push(KnownHost {
            host: host.to_ascii_lowercase(),
            port,
            key,
        });
    }

    /// True if there was a key to forget.
    pub fn forget(&mut self, host: &str, port: u16) -> bool {
        let before = self.hosts.len();
        self.hosts.retain(|known| !known.is(host, port));
        self.hosts.len() < before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(fingerprint: &str) -> HostKey {
        HostKey {
            algorithm: "ssh-ed25519".into(),
            fingerprint: fingerprint.into(),
        }
    }

    #[test]
    fn keys_belong_to_a_host_and_a_port() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts.toml");
        let mut hosts = KnownHosts::load(&path).unwrap();
        hosts.trust("Example.com", 22, key("a"));
        hosts.trust("example.com", 2222, key("b"));
        hosts.trust("example.com", 22, key("c"));
        hosts.save(&path).unwrap();
        let mut hosts = KnownHosts::load(&path).unwrap();
        assert_eq!(hosts.key("EXAMPLE.com", 22), Some(&key("c")));
        assert_eq!(hosts.key("example.com", 2222), Some(&key("b")));
        assert_eq!(hosts.key("example.org", 22), None);
        assert!(hosts.forget("example.com", 22));
        assert!(!hosts.forget("example.com", 22));
        assert_eq!(hosts.key("example.com", 22), None);
    }

    #[test]
    fn a_broken_file_is_not_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts.toml");
        std::fs::write(&path, "[[hosts]]\nhost = 'a'").unwrap();
        assert!(KnownHosts::load(&path).is_err());
    }
}
