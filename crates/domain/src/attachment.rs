// SPDX-License-Identifier: AGPL-3.0-only

//! Object-storage-backed attachments, deduplicated by content hash
//! (DESIGN §5 ATTACHMENT).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::AttachmentId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: AttachmentId,
    /// SHA-256 content hash; the dedup key.
    pub sha256: Vec<u8>,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: i64,
    /// Key within the object store.
    pub storage_key: String,
    /// False between upload start and finalization.
    pub finalized: bool,
    pub created_at: DateTime<Utc>,
}

impl Attachment {
    pub fn sha256_hex(&self) -> String {
        self.sha256.iter().map(|b| format!("{b:02x}")).collect()
    }
}
