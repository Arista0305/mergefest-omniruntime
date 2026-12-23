//! Key-value storage for apps, kept in memory.
//!
//! One [`Storage`] holds the data of every app a host runs. An app is only ever given an
//! [`AppStorage`], which is tied to its own name and has no way to name another app. That
//! is what keeps apps out of each other's data: not a check an app could skip, but the
//! absence of any way to ask.
//!
//! Data lives as long as the `Storage` value does. Saving it to disk is an open issue.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// The longest key, in bytes.
pub const MAX_KEY_BYTES: usize = 256;

type Entries = HashMap<Vec<u8>, Vec<u8>>;

/// The storage of every app. Cheap to clone: clones share the same data.
#[derive(Clone, Debug, Default)]
pub struct Storage {
    apps: Arc<Mutex<HashMap<String, Entries>>>,
}

impl Storage {
    /// Empty storage.
    pub fn new() -> Self {
        Self::default()
    }

    /// The storage of the app called `app`, and nothing else. The app may store up to
    /// `max_bytes` of keys and values together.
    ///
    /// The limit is checked when the app writes. An app that already stores more, because
    /// its limit was lowered, keeps its data and can read and delete it, but can't write
    /// until the write leaves it within the limit.
    pub fn for_app(&self, app: &str, max_bytes: usize) -> AppStorage {
        AppStorage {
            storage: self.clone(),
            app: app.to_owned(),
            max_bytes,
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Entries>> {
        // A panic while holding the lock can't leave the map half-changed, so carry on.
        self.apps
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Why a storage change was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StorageError {
    /// The key is empty or longer than [`MAX_KEY_BYTES`].
    #[error("keys must be 1 to {MAX_KEY_BYTES} bytes")]
    InvalidKey,
    /// The write would leave the app storing more than its limit.
    #[error("the app would be storing more than `limits.storage_kb` allows")]
    QuotaExceeded,
}

/// One app's storage.
#[derive(Clone, Debug)]
pub struct AppStorage {
    storage: Storage,
    app: String,
    max_bytes: usize,
}

fn check_key(key: &[u8]) -> Result<(), StorageError> {
    if key.is_empty() || key.len() > MAX_KEY_BYTES {
        return Err(StorageError::InvalidKey);
    }
    Ok(())
}

impl AppStorage {
    /// The value of `key`, if it is set.
    pub fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.storage.lock().get(&self.app)?.get(key).cloned()
    }

    /// Sets `key` to `value`.
    pub fn set(&self, key: &[u8], value: &[u8]) -> Result<(), StorageError> {
        check_key(key)?;
        let mut apps = self.storage.lock();
        let entries = apps.entry(self.app.clone()).or_default();
        let used: usize = entries
            .iter()
            .filter(|(k, _)| k.as_slice() != key)
            .map(|(k, v)| k.len() + v.len())
            .sum();
        if used + key.len() + value.len() > self.max_bytes {
            return Err(StorageError::QuotaExceeded);
        }
        entries.insert(key.to_vec(), value.to_vec());
        Ok(())
    }

    /// Removes `key` and returns whether it existed. The next write measures
    /// quota from the remaining entries.
    pub fn delete(&self, key: &[u8]) -> Result<bool, StorageError> {
        check_key(key)?;
        let mut apps = self.storage.lock();
        Ok(apps
            .get_mut(&self.app)
            .is_some_and(|entries| entries.remove(key).is_some()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_frees_the_key_and_value_quota() {
        let store = Storage::new().for_app("notes", 1024);
        let key = [0xff; MAX_KEY_BYTES];
        let value = vec![0; 1024 - key.len()];
        store.set(&key, &value).unwrap();
        assert_eq!(store.set(b"x", b""), Err(StorageError::QuotaExceeded));

        assert_eq!(store.delete(&key), Ok(true));
        assert_eq!(store.delete(&key), Ok(false));
        store.set(&[0; MAX_KEY_BYTES], &value).unwrap();
    }

    #[test]
    fn lowering_the_limit_keeps_the_data_and_refuses_writes_until_it_fits() {
        let storage = Storage::new();
        let before = storage.for_app("notes", 2048);
        before.set(b"a", &[1; 1000]).unwrap();
        before.set(b"b", &[2; 1000]).unwrap();

        let after = storage.for_app("notes", 1024);
        assert_eq!(after.get(b"a"), Some(vec![1; 1000]));
        assert_eq!(after.set(b"c", b""), Err(StorageError::QuotaExceeded));
        // Smaller than what it replaces, but still over the limit with `b`.
        assert_eq!(after.set(b"a", &[1; 500]), Err(StorageError::QuotaExceeded));
        assert_eq!(after.get(b"a"), Some(vec![1; 1000]));

        assert_eq!(after.delete(b"b"), Ok(true));
        after.set(b"c", b"").unwrap();
    }
}
