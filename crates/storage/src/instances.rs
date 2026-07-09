// SPDX-License-Identifier: AGPL-3.0-only

//! Materialized occurrences: the regenerable cache with stable identities
//! (DESIGN §5).
//!
//! The regeneration writer surface (`create_batch` / `align` /
//! `mark_cancelled` / `prune`) takes plain parameter structs, so this
//! crate does not depend on the `recurrence` crate — the server maps a
//! `RegenerationPlan` onto these calls, in bounded transactions.
//!
//! Plan-driven writes (`align`, `mark_cancelled`) carry `NOT detached` in
//! their WHERE clause: a detached override can never be moved or
//! re-statused by regeneration, only by the explicit override/reset paths.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use domain::{EventId, EventInstance, InstanceId, InstanceStatus};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::{Result, StorageError, parse_col};

/// One occurrence to materialize.
#[derive(Debug, Clone)]
pub struct NewInstanceRow {
    pub event_id: EventId,
    pub original_start: DateTime<Utc>,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

/// Organizer override of a single occurrence; `None` leaves a field as-is.
#[derive(Debug, Clone, Default)]
pub struct InstanceOverride {
    pub start: Option<DateTime<Utc>>,
    pub end: Option<DateTime<Utc>>,
    /// `Some(None)` clears the override; `None` leaves it unchanged.
    pub title_override: Option<Option<String>>,
    pub description_override: Option<Option<String>>,
}

struct InstanceRow {
    id: Uuid,
    event_id: Uuid,
    original_start: DateTime<Utc>,
    start_at: DateTime<Utc>,
    end_at: DateTime<Utc>,
    status: String,
    detached: bool,
    title_override: Option<String>,
    description_override: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

fn into_instance(r: InstanceRow) -> Result<EventInstance> {
    Ok(EventInstance {
        id: InstanceId(r.id),
        event_id: EventId(r.event_id),
        original_start: r.original_start,
        start: r.start_at,
        end: r.end_at,
        status: parse_col(
            InstanceStatus::parse(&r.status),
            "event_instances",
            "status",
            &r.status,
        )?,
        detached: r.detached,
        title_override: r.title_override,
        description_override: r.description_override,
        created_at: r.created_at,
        updated_at: r.updated_at,
    })
}

pub struct InstanceRepo;

impl InstanceRepo {
    /// Materializes a batch of occurrences in one statement. Rows whose
    /// `(event_id, original_start)` identity already exists are skipped
    /// (regeneration idempotence), so the returned set may be smaller
    /// than the input.
    pub async fn create_batch(
        conn: &mut PgConnection,
        rows: &[NewInstanceRow],
    ) -> Result<Vec<EventInstance>> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let event_ids: Vec<Uuid> = rows.iter().map(|r| r.event_id.0).collect();
        let originals: Vec<DateTime<Utc>> = rows.iter().map(|r| r.original_start).collect();
        let starts: Vec<DateTime<Utc>> = rows.iter().map(|r| r.start).collect();
        let ends: Vec<DateTime<Utc>> = rows.iter().map(|r| r.end).collect();
        let created = sqlx::query_as!(
            InstanceRow,
            r#"
            INSERT INTO event_instances (event_id, original_start, start_at, end_at)
            SELECT * FROM UNNEST($1::uuid[], $2::timestamptz[], $3::timestamptz[], $4::timestamptz[])
            ON CONFLICT (event_id, original_start) DO NOTHING
            RETURNING
                id, event_id, original_start, start_at, end_at, status,
                detached, title_override, description_override,
                created_at, updated_at
            "#,
            &event_ids,
            &originals,
            &starts,
            &ends,
        )
        .fetch_all(conn)
        .await?;
        created.into_iter().map(into_instance).collect()
    }

    /// Retargets an undetached occurrence to its rule-computed times —
    /// including its identity anchor, which the same-local-date fallback
    /// may move (recurrence `InstanceUpdate::Align`) — and returns it to
    /// `scheduled` (covers both drift alignment and revival of a
    /// rule-cancelled night). No-op on detached rows.
    pub async fn align(
        conn: &mut PgConnection,
        id: InstanceId,
        original_start: DateTime<Utc>,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<()> {
        sqlx::query!(
            r#"
            UPDATE event_instances
            SET original_start = $2, start_at = $3, end_at = $4,
                status = 'scheduled', updated_at = now()
            WHERE id = $1 AND NOT detached
            "#,
            id.0,
            original_start,
            start,
            end,
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    /// Marks an undetached occurrence cancelled because the rule no longer
    /// produces it (kept, never silently dropped — DESIGN §5). The row
    /// stays undetached so a later rule change can revive it via `align`.
    pub async fn mark_cancelled(conn: &mut PgConnection, id: InstanceId) -> Result<()> {
        sqlx::query!(
            r#"
            UPDATE event_instances
            SET status = 'cancelled', updated_at = now()
            WHERE id = $1 AND NOT detached
            "#,
            id.0,
        )
        .execute(conn)
        .await?;
        Ok(())
    }

    /// Cancels every occurrence of an event (series-level cancellation
    /// propagates — PRD §6.1). Detached rows are cancelled too: the whole
    /// series is being cancelled, which subsumes any single-night edit.
    pub async fn cancel_all_for_event(conn: &mut PgConnection, event: EventId) -> Result<u64> {
        let res = sqlx::query!(
            r#"
            UPDATE event_instances
            SET status = 'cancelled', updated_at = now()
            WHERE event_id = $1 AND status <> 'cancelled'
            "#,
            event.0,
        )
        .execute(conn)
        .await?;
        Ok(res.rows_affected())
    }

    /// Deletes instances by id. The plan layer guarantees these are
    /// beyond-horizon, attendee-free, and undetached; the `NOT detached`
    /// guard is re-asserted here.
    pub async fn prune(conn: &mut PgConnection, ids: &[InstanceId]) -> Result<u64> {
        if ids.is_empty() {
            return Ok(0);
        }
        let raw: Vec<Uuid> = ids.iter().map(|i| i.0).collect();
        let res = sqlx::query!(
            "DELETE FROM event_instances WHERE id = ANY($1) AND NOT detached",
            &raw,
        )
        .execute(conn)
        .await?;
        Ok(res.rows_affected())
    }

    pub async fn get(conn: &mut PgConnection, id: InstanceId) -> Result<EventInstance> {
        let row = sqlx::query_as!(
            InstanceRow,
            r#"
            SELECT
                id, event_id, original_start, start_at, end_at, status,
                detached, title_override, description_override,
                created_at, updated_at
            FROM event_instances WHERE id = $1
            "#,
            id.0,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_instance(row)
    }

    /// All occurrences of one event, ordered by `original_start`.
    pub async fn list_for_event(
        conn: &mut PgConnection,
        event: EventId,
    ) -> Result<Vec<EventInstance>> {
        let rows = sqlx::query_as!(
            InstanceRow,
            r#"
            SELECT
                id, event_id, original_start, start_at, end_at, status,
                detached, title_override, description_override,
                created_at, updated_at
            FROM event_instances WHERE event_id = $1 ORDER BY original_start
            "#,
            event.0,
        )
        .fetch_all(conn)
        .await?;
        rows.into_iter().map(into_instance).collect()
    }

    /// Occurrences starting within `[from, until)`, across all events,
    /// ordered by start.
    pub async fn list_range(
        conn: &mut PgConnection,
        from: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> Result<Vec<EventInstance>> {
        let rows = sqlx::query_as!(
            InstanceRow,
            r#"
            SELECT
                id, event_id, original_start, start_at, end_at, status,
                detached, title_override, description_override,
                created_at, updated_at
            FROM event_instances
            WHERE start_at >= $1 AND start_at < $2
            ORDER BY start_at, id
            "#,
            from,
            until,
        )
        .fetch_all(conn)
        .await?;
        rows.into_iter().map(into_instance).collect()
    }

    /// Organizer-cancels one occurrence: cancelled AND detached, so the
    /// cancellation survives regeneration until explicitly reset.
    pub async fn cancel(conn: &mut PgConnection, id: InstanceId) -> Result<EventInstance> {
        let row = sqlx::query_as!(
            InstanceRow,
            r#"
            UPDATE event_instances
            SET status = 'cancelled', detached = true, updated_at = now()
            WHERE id = $1
            RETURNING
                id, event_id, original_start, start_at, end_at, status,
                detached, title_override, description_override,
                created_at, updated_at
            "#,
            id.0,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_instance(row)
    }

    /// Applies an organizer override and detaches the occurrence
    /// (DESIGN §5: detached overrides win over regeneration).
    pub async fn override_instance(
        conn: &mut PgConnection,
        id: InstanceId,
        ov: &InstanceOverride,
    ) -> Result<EventInstance> {
        let row = sqlx::query_as!(
            InstanceRow,
            r#"
            UPDATE event_instances SET
                start_at = COALESCE($2, start_at),
                end_at = COALESCE($3, end_at),
                title_override = CASE WHEN $4 THEN $5 ELSE title_override END,
                description_override = CASE WHEN $6 THEN $7 ELSE description_override END,
                detached = true,
                updated_at = now()
            WHERE id = $1
            RETURNING
                id, event_id, original_start, start_at, end_at, status,
                detached, title_override, description_override,
                created_at, updated_at
            "#,
            id.0,
            ov.start,
            ov.end,
            ov.title_override.is_some(),
            ov.title_override.as_ref().and_then(|t| t.as_deref()),
            ov.description_override.is_some(),
            ov.description_override.as_ref().and_then(|d| d.as_deref()),
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_instance(row)
    }

    /// Explicitly returns a detached occurrence to rule control
    /// (DESIGN §5): overrides cleared, status `scheduled`, times set to
    /// the rule-computed `start`/`end` the caller derived from
    /// `original_start` and the current rule.
    pub async fn reset_override(
        conn: &mut PgConnection,
        id: InstanceId,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<EventInstance> {
        let row = sqlx::query_as!(
            InstanceRow,
            r#"
            UPDATE event_instances SET
                start_at = $2, end_at = $3,
                status = 'scheduled', detached = false,
                title_override = NULL, description_override = NULL,
                updated_at = now()
            WHERE id = $1
            RETURNING
                id, event_id, original_start, start_at, end_at, status,
                detached, title_override, description_override,
                created_at, updated_at
            "#,
            id.0,
            start,
            end,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_instance(row)
    }

    /// Attendee count per occurrence of one event. Counts every RSVP row
    /// (pending included): the regeneration prune guard is deliberately
    /// conservative — a pending RSVP is enough to keep an occurrence.
    pub async fn attendee_counts(
        conn: &mut PgConnection,
        event: EventId,
    ) -> Result<HashMap<InstanceId, u32>> {
        let rows = sqlx::query!(
            r#"
            SELECT a.instance_id, COUNT(*) AS "count!"
            FROM attendees a
            JOIN event_instances i ON i.id = a.instance_id
            WHERE i.event_id = $1
            GROUP BY a.instance_id
            "#,
            event.0,
        )
        .fetch_all(conn)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (InstanceId(r.instance_id), r.count as u32))
            .collect())
    }
}
