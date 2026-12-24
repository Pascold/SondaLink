//! Passwords. Saved ones live in the system password store (Windows
//! Credential Manager, macOS Keychain, Secret Service on Linux) under the
//! service name `SondaLink` and never in a file.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use serde::Deserialize;
use zeroize::Zeroizing;

/// A password, a passphrase or a one-time code. It cannot be printed or
/// serialized, and its memory is wiped when it is dropped.
#[derive(Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// The text itself, for the one place that hands it to a server.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self(Zeroizing::new(text))
    }
}

impl From<&str> for Secret {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// Where passwords are kept. The calls may block (the system can ask the
/// user to unlock the store), so they never run on the window's thread.
pub trait SecretStore: Send + Sync {
    /// The saved password of a session, `None` if there is none.
    fn get(&self, session_id: &str) -> Result<Option<Secret>, String>;
    fn set(&self, session_id: &str, secret: &Secret) -> Result<(), String>;
    /// Removes the saved password; succeeds if there was none.
    fn delete(&self, session_id: &str) -> Result<(), String>;
}

/// The system password store.
#[derive(Debug, Default)]
pub struct KeyringStore;

impl KeyringStore {
    fn entry(session_id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(crate::APP_NAME, &account(session_id)).map_err(|e| describe(&e))
    }
}

/// Account name of a session's password in the store.
fn account(session_id: &str) -> String {
    format!("session-{session_id}")
}

/// The message of an error, without what the store held: some variants
/// carry the bytes of the password.
fn describe(error: &keyring::Error) -> String {
    match error {
        keyring::Error::BadEncoding(_) => "the saved password is not text".to_owned(),
        error => error.to_string(),
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, session_id: &str) -> Result<Option<Secret>, String> {
        match Self::entry(session_id)?.get_password() {
            Ok(password) => Ok(Some(password.into())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(describe(&e)),
        }
    }

    fn set(&self, session_id: &str, secret: &Secret) -> Result<(), String> {
        Self::entry(session_id)?
            .set_password(secret.expose())
            .map_err(|e| describe(&e))
    }

    fn delete(&self, session_id: &str) -> Result<(), String> {
        match Self::entry(session_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(describe(&e)),
        }
    }
}

/// Keeps passwords in memory only; for tests.
#[derive(Debug, Default)]
pub struct MemoryStore(Mutex<HashMap<String, Secret>>);

impl MemoryStore {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, Secret>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, session_id: &str) -> Result<Option<Secret>, String> {
        Ok(self.map().get(session_id).cloned())
    }

    fn set(&self, session_id: &str, secret: &Secret) -> Result<(), String> {
        self.map().insert(session_id.to_owned(), secret.clone());
        Ok(())
    }

    fn delete(&self, session_id: &str) -> Result<(), String> {
        self.map().remove(session_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_not_printed() {
        let secret = Secret::from("hunter2");
        assert_eq!(format!("{secret:?}"), "Secret(***)");
        assert_eq!(secret.expose(), "hunter2");
        let error = keyring::Error::BadEncoding(b"hunter2".to_vec());
        assert!(!describe(&error).contains("hunter2"));
    }

    fn round_trip(store: &dyn SecretStore, id: &str) {
        let secret = Secret::from("zażółć-123");
        store.set(id, &secret).unwrap();
        assert_eq!(store.get(id).unwrap(), Some(secret));
        store.delete(id).unwrap();
        assert_eq!(store.get(id).unwrap(), None);
        // Nothing to delete is fine.
        store.delete(id).unwrap();
    }

    #[test]
    fn the_memory_store_keeps_what_it_is_given() {
        round_trip(&MemoryStore::default(), "a");
    }

    /// Writes, reads and removes a real entry in the system password store.
    #[test]
    #[ignore = "uses the system password store"]
    fn the_system_store_keeps_what_it_is_given() {
        round_trip(&KeyringStore, "test-round-trip");
    }
}
