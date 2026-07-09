// SPDX-License-Identifier: AGPL-3.0-only

//! Connected calendar sources and their sync bookkeeping (DESIGN §5
//! CALENDAR_SOURCE). The poller stores conditional-GET validators here;
//! sync outcomes land as status + error text.

use chrono::{DateTime, Utc};
use domain::{CalendarSource, SourceId, SyncStatus};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::{Result, StorageError, parse_col};

/// New validators + outcome after a sync attempt.
#[derive(Debug, Clone)]
pub enum SyncBookkeeping {
    /// A successful sync (fetched or not-modified). `etag`/`last_modified`
    /// replace the stored validators when present.
    Ok {
        etag: Option<String>,
        last_modified: Option<String>,
    },
    /// A failed sync; validators are left untouched.
    Error { message: String },
}

struct SourceRow {
    id: Uuid,
    name: String,
    url: String,
    etag: Option<String>,
    last_modified: Option<String>,
    sync_status: String,
    last_synced_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

fn into_source(r: SourceRow) -> Result<CalendarSource> {
    Ok(CalendarSource {
        id: SourceId(r.id),
        name: r.name,
        url: r.url,
        etag: r.etag,
        last_modified: r.last_modified,
        sync_status: parse_col(
            SyncStatus::parse(&r.sync_status),
            "calendar_sources",
            "sync_status",
            &r.sync_status,
        )?,
        last_synced_at: r.last_synced_at,
        last_error: r.last_error,
        created_at: r.created_at,
        updated_at: r.updated_at,
    })
}

pub struct CalendarSourceRepo;

impl CalendarSourceRepo {
    pub async fn create(conn: &mut PgConnection, name: &str, url: &str) -> Result<CalendarSource> {
        let row = sqlx::query_as!(
            SourceRow,
            r#"
            INSERT INTO calendar_sources (name, url) VALUES ($1, $2)
            RETURNING id, name, url, etag, last_modified, sync_status,
                      last_synced_at, last_error, created_at, updated_at
            "#,
            name,
            url,
        )
        .fetch_one(conn)
        .await?;
        into_source(row)
    }

    pub async fn get(conn: &mut PgConnection, id: SourceId) -> Result<CalendarSource> {
        let row = sqlx::query_as!(
            SourceRow,
            r#"
            SELECT id, name, url, etag, last_modified, sync_status,
                   last_synced_at, last_error, created_at, updated_at
            FROM calendar_sources WHERE id = $1
            "#,
            id.0,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_source(row)
    }

    pub async fn list(conn: &mut PgConnection) -> Result<Vec<CalendarSource>> {
        let rows = sqlx::query_as!(
            SourceRow,
            r#"
            SELECT id, name, url, etag, last_modified, sync_status,
                   last_synced_at, last_error, created_at, updated_at
            FROM calendar_sources ORDER BY created_at, id
            "#,
        )
        .fetch_all(conn)
        .await?;
        rows.into_iter().map(into_source).collect()
    }

    /// Removes a source. Its mirrors go with it; adopted events survive
    /// with `calendar_source_id` nulled (the FK is ON DELETE SET NULL, and
    /// the caller deletes mirrors first — see the service layer).
    pub async fn delete(conn: &mut PgConnection, id: SourceId) -> Result<()> {
        let res = sqlx::query!("DELETE FROM calendar_sources WHERE id = $1", id.0)
            .execute(conn)
            .await?;
        if res.rows_affected() == 0 {
            return Err(StorageError::NotFound);
        }
        Ok(())
    }

    /// Records a sync attempt's outcome and (on success) new validators.
    pub async fn record_sync(
        conn: &mut PgConnection,
        id: SourceId,
        outcome: &SyncBookkeeping,
    ) -> Result<CalendarSource> {
        let row = match outcome {
            SyncBookkeeping::Ok {
                etag,
                last_modified,
            } => {
                sqlx::query_as!(
                    SourceRow,
                    r#"
                    UPDATE calendar_sources SET
                        etag = COALESCE($2, etag),
                        last_modified = COALESCE($3, last_modified),
                        sync_status = 'ok', last_synced_at = now(),
                        last_error = NULL, updated_at = now()
                    WHERE id = $1
                    RETURNING id, name, url, etag, last_modified, sync_status,
                              last_synced_at, last_error, created_at, updated_at
                    "#,
                    id.0,
                    etag.as_deref(),
                    last_modified.as_deref(),
                )
                .fetch_optional(conn)
                .await?
            }
            SyncBookkeeping::Error { message } => {
                sqlx::query_as!(
                    SourceRow,
                    r#"
                    UPDATE calendar_sources SET
                        sync_status = 'error', last_error = $2, updated_at = now()
                    WHERE id = $1
                    RETURNING id, name, url, etag, last_modified, sync_status,
                              last_synced_at, last_error, created_at, updated_at
                    "#,
                    id.0,
                    message,
                )
                .fetch_optional(conn)
                .await?
            }
        };
        into_source(row.ok_or(StorageError::NotFound)?)
    }

    /// Number of events currently associated with each source (for the
    /// admin source list's `event_count`).
    pub async fn event_count(conn: &mut PgConnection, id: SourceId) -> Result<i64> {
        let n = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "n!" FROM events WHERE calendar_source_id = $1"#,
            id.0,
        )
        .fetch_one(conn)
        .await?;
        Ok(n)
    }

    /// Deletes this source's non-adopted mirrors (used when removing a
    /// source: mirrored events are removed with it; adopted events are
    /// locally owned and always survive — proto RemoveSourceRequest).
    pub async fn delete_mirrors(conn: &mut PgConnection, id: SourceId) -> Result<u64> {
        let res = sqlx::query!(
            "DELETE FROM events WHERE calendar_source_id = $1 AND ownership = 'mirror'",
            id.0,
        )
        .execute(conn)
        .await?;
        Ok(res.rows_affected())
    }
}
