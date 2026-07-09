// SPDX-License-Identifier: AGPL-3.0-only

//! Attachment rows: content-hash-deduplicated file metadata (DESIGN §5
//! ATTACHMENT) and the event↔attachment association. The bytes live in
//! object storage (the `attachments` crate); these rows are the index.

use chrono::{DateTime, Utc};
use domain::{Attachment, AttachmentId, EventId};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::{Result, StorageError};

#[derive(Debug, Clone)]
pub struct NewAttachment {
    /// SHA-256 content hash; the dedup key.
    pub sha256: Vec<u8>,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub storage_key: String,
}

struct AttachmentRow {
    id: Uuid,
    sha256: Vec<u8>,
    file_name: String,
    content_type: String,
    size_bytes: i64,
    storage_key: String,
    finalized: bool,
    created_at: DateTime<Utc>,
}

fn into_attachment(r: AttachmentRow) -> Attachment {
    Attachment {
        id: AttachmentId(r.id),
        sha256: r.sha256,
        file_name: r.file_name,
        content_type: r.content_type,
        size_bytes: r.size_bytes,
        storage_key: r.storage_key,
        finalized: r.finalized,
        created_at: r.created_at,
    }
}

pub struct AttachmentRepo;

impl AttachmentRepo {
    /// Looks up an attachment by content hash (the dedup check behind
    /// StartUpload's `already_exists`).
    /// Looks up a finalized attachment by its object-store key (the
    /// public serving path).
    pub async fn get_by_key(conn: &mut PgConnection, key: &str) -> Result<Option<Attachment>> {
        let row = sqlx::query_as!(
            AttachmentRow,
            r#"
            SELECT id, sha256, file_name, content_type, size_bytes,
                   storage_key, finalized, created_at
            FROM attachments WHERE storage_key = $1 AND finalized
            "#,
            key,
        )
        .fetch_optional(conn)
        .await?;
        Ok(row.map(into_attachment))
    }

    pub async fn get_by_hash(conn: &mut PgConnection, sha256: &[u8]) -> Result<Option<Attachment>> {
        let row = sqlx::query_as!(
            AttachmentRow,
            r#"
            SELECT id, sha256, file_name, content_type, size_bytes,
                   storage_key, finalized, created_at
            FROM attachments WHERE sha256 = $1
            "#,
            sha256,
        )
        .fetch_optional(conn)
        .await?;
        Ok(row.map(into_attachment))
    }

    /// Registers a pending upload (finalized = false).
    pub async fn create_pending(
        conn: &mut PgConnection,
        new: &NewAttachment,
    ) -> Result<Attachment> {
        let row = sqlx::query_as!(
            AttachmentRow,
            r#"
            INSERT INTO attachments (sha256, file_name, content_type, size_bytes, storage_key)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, sha256, file_name, content_type, size_bytes,
                      storage_key, finalized, created_at
            "#,
            &new.sha256,
            new.file_name,
            new.content_type,
            new.size_bytes,
            new.storage_key,
        )
        .fetch_one(conn)
        .await?;
        Ok(into_attachment(row))
    }

    pub async fn get(conn: &mut PgConnection, id: AttachmentId) -> Result<Attachment> {
        let row = sqlx::query_as!(
            AttachmentRow,
            r#"
            SELECT id, sha256, file_name, content_type, size_bytes,
                   storage_key, finalized, created_at
            FROM attachments WHERE id = $1
            "#,
            id.0,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        Ok(into_attachment(row))
    }

    pub async fn finalize(conn: &mut PgConnection, id: AttachmentId) -> Result<Attachment> {
        let row = sqlx::query_as!(
            AttachmentRow,
            r#"
            UPDATE attachments SET finalized = true WHERE id = $1
            RETURNING id, sha256, file_name, content_type, size_bytes,
                      storage_key, finalized, created_at
            "#,
            id.0,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        Ok(into_attachment(row))
    }

    pub async fn list_for_event(
        conn: &mut PgConnection,
        event: EventId,
    ) -> Result<Vec<Attachment>> {
        let rows = sqlx::query_as!(
            AttachmentRow,
            r#"
            SELECT a.id, a.sha256, a.file_name, a.content_type, a.size_bytes,
                   a.storage_key, a.finalized, a.created_at
            FROM attachments a
            JOIN event_attachments ea ON ea.attachment_id = a.id
            WHERE ea.event_id = $1
            ORDER BY a.created_at, a.id
            "#,
            event.0,
        )
        .fetch_all(conn)
        .await?;
        Ok(rows.into_iter().map(into_attachment).collect())
    }

    /// Associates an attachment with an event (idempotent).
    pub async fn attach_to_event(
        conn: &mut PgConnection,
        event: EventId,
        attachment: AttachmentId,
    ) -> Result<()> {
        sqlx::query!(
            r#"
            INSERT INTO event_attachments (event_id, attachment_id)
            VALUES ($1, $2) ON CONFLICT DO NOTHING
            "#,
            event.0,
            attachment.0,
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    pub async fn detach_from_event(
        conn: &mut PgConnection,
        event: EventId,
        attachment: AttachmentId,
    ) -> Result<()> {
        sqlx::query!(
            "DELETE FROM event_attachments WHERE event_id = $1 AND attachment_id = $2",
            event.0,
            attachment.0,
        )
        .execute(conn)
        .await?;
        Ok(())
    }
}
