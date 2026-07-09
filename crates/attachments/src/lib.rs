// SPDX-License-Identifier: AGPL-3.0-only

//! Object-storage integration for attachments, deduplicated by content hash.
//!
//! A small trait with a local filesystem implementation for dev/test
//! (IMPLEMENTATION_PLAN §2); the S3-compatible (R2) implementation is a
//! drop-in behind the same trait when a real deployment points at R2.
//! Metadata rows live in `storage`; this crate owns only the bytes.

use std::path::{Component, Path, PathBuf};

use async_trait::async_trait;
use sha2::{Digest, Sha256};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("object not found: {0}")]
    NotFound(String),
    #[error("invalid storage key: {0}")]
    InvalidKey(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Object storage for attachment bytes (DESIGN §4 Attachments). Keys are
/// chosen by the caller (content-hash-derived, see [`storage_key`]).
#[async_trait]
pub trait ObjectStore: Send + Sync {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), StoreError>;
    async fn get(&self, key: &str) -> Result<Vec<u8>, StoreError>;
    async fn exists(&self, key: &str) -> Result<bool, StoreError>;
    async fn delete(&self, key: &str) -> Result<(), StoreError>;
}

/// The canonical storage key for a content hash: fan-out by prefix so a
/// directory (or bucket listing) never accumulates one flat namespace.
pub fn storage_key(sha256: &[u8]) -> String {
    let hex = hex::encode(sha256);
    format!("{}/{}", &hex[..2], &hex[2..])
}

/// SHA-256 of a byte body, for upload verification against the declared
/// content hash.
pub fn content_hash(bytes: &[u8]) -> Vec<u8> {
    Sha256::digest(bytes).to_vec()
}

/// Local filesystem implementation (dev/test, and the Run 1 default).
#[derive(Debug, Clone)]
pub struct LocalFsStore {
    root: PathBuf,
}

impl LocalFsStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Rejects keys that could escape the root (`..`, absolute paths).
    fn resolve(&self, key: &str) -> Result<PathBuf, StoreError> {
        let rel = Path::new(key);
        let clean = rel.components().all(|c| matches!(c, Component::Normal(_)));
        if key.is_empty() || !clean {
            return Err(StoreError::InvalidKey(key.to_owned()));
        }
        Ok(self.root.join(rel))
    }
}

#[async_trait]
impl ObjectStore for LocalFsStore {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let path = self.resolve(key)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        // Write-then-rename so a crashed upload never leaves a partial
        // object at the final key.
        let tmp = path.with_extension("partial");
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Vec<u8>, StoreError> {
        let path = self.resolve(key)?;
        match tokio::fs::read(&path).await {
            Ok(bytes) => Ok(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(StoreError::NotFound(key.to_owned()))
            }
            Err(e) => Err(e.into()),
        }
    }

    async fn exists(&self, key: &str) -> Result<bool, StoreError> {
        let path = self.resolve(key)?;
        Ok(tokio::fs::try_exists(&path).await?)
    }

    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        let path = self.resolve(key)?;
        match tokio::fs::remove_file(&path).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(StoreError::NotFound(key.to_owned()))
            }
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, LocalFsStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = LocalFsStore::new(dir.path());
        (dir, store)
    }

    #[tokio::test]
    async fn put_get_exists_delete_round_trip() {
        let (_dir, store) = store();
        let body = b"attachment body";
        let key = storage_key(&content_hash(body));

        assert!(!store.exists(&key).await.unwrap());
        store.put(&key, body).await.unwrap();
        assert!(store.exists(&key).await.unwrap());
        assert_eq!(store.get(&key).await.unwrap(), body);
        store.delete(&key).await.unwrap();
        assert!(matches!(
            store.get(&key).await,
            Err(StoreError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn traversal_keys_are_rejected() {
        let (_dir, store) = store();
        for key in ["../escape", "/etc/passwd", "a/../../b", ""] {
            assert!(
                matches!(store.put(key, b"x").await, Err(StoreError::InvalidKey(_))),
                "key {key:?} must be rejected"
            );
        }
    }

    #[test]
    fn storage_key_fans_out_by_prefix() {
        let hash = content_hash(b"x");
        let key = storage_key(&hash);
        assert_eq!(key.len(), 64 + 1);
        assert_eq!(&key[2..3], "/");
    }
}
