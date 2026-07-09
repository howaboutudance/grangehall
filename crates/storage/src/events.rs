// SPDX-License-Identifier: AGPL-3.0-only

//! Canonical events (series parents): CRUD, adoption, and the
//! sync-facing mirror helpers keyed by `(calendar_source_id, ical_uid)`.
//!
//! Ownership rules (PRD §6.3) are enforced in SQL, not by convention:
//! mirror-update and mirror-cancel statements carry `ownership = 'mirror'`
//! in their WHERE clause, so an adopted (owned) event can never be
//! overwritten by a re-sync regardless of caller behavior.

use chrono::{DateTime, Utc};
use domain::{
    Event, EventId, EventOrigin, EventOwnership, EventStatus, Location, Recurrence, SourceId,
};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::{Result, StorageError, parse_col};

/// Fields for a locally created event (origin `local`, ownership `owned`).
#[derive(Debug, Clone)]
pub struct NewEvent {
    pub title: String,
    pub description: String,
    /// IANA zone name.
    pub timezone: String,
    pub dtstart: DateTime<Utc>,
    pub dtend: DateTime<Utc>,
    pub recurrence: Option<Recurrence>,
    pub location: Location,
    pub federate: bool,
}

/// Fields for a mirror created from an ingested feed (origin `ingested`,
/// ownership `mirror`). Mirrors may arrive already cancelled.
#[derive(Debug, Clone)]
pub struct NewMirrorEvent {
    pub source_id: SourceId,
    pub ical_uid: String,
    pub ical_sequence: Option<i32>,
    pub raw_ical: Option<String>,
    pub status: EventStatus,
    pub event: NewEvent,
}

/// Full-value update of an owned event's editable fields.
#[derive(Debug, Clone)]
pub struct EventUpdate {
    pub title: String,
    pub description: String,
    pub timezone: String,
    pub dtstart: DateTime<Utc>,
    pub dtend: DateTime<Utc>,
    pub recurrence: Option<Recurrence>,
    pub location: Location,
    pub federate: bool,
}

/// Sync-driven update of a mirror; applied only while ownership is still
/// `mirror`.
#[derive(Debug, Clone)]
pub struct MirrorUpdate {
    pub ical_sequence: Option<i32>,
    pub raw_ical: Option<String>,
    pub status: EventStatus,
    pub event: EventUpdate,
}

struct EventRow {
    id: Uuid,
    title: String,
    description: String,
    timezone: String,
    dtstart: DateTime<Utc>,
    dtend: DateTime<Utc>,
    rrule: Option<String>,
    exdates: Vec<DateTime<Utc>>,
    rdates: Vec<DateTime<Utc>>,
    status: String,
    location_name: String,
    location_address: String,
    latitude: Option<f64>,
    longitude: Option<f64>,
    origin: String,
    ownership: String,
    calendar_source_id: Option<Uuid>,
    ical_uid: Option<String>,
    ical_sequence: Option<i32>,
    raw_ical: Option<String>,
    federate: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

fn into_event(r: EventRow) -> Result<Event> {
    Ok(Event {
        id: EventId(r.id),
        title: r.title,
        description: r.description,
        timezone: r.timezone,
        dtstart: r.dtstart,
        dtend: r.dtend,
        recurrence: r.rrule.map(|rrule| Recurrence {
            rrule,
            exdates: r.exdates,
            rdates: r.rdates,
        }),
        status: parse_col(EventStatus::parse(&r.status), "events", "status", &r.status)?,
        location: Location {
            name: r.location_name,
            address: r.location_address,
            latitude: r.latitude,
            longitude: r.longitude,
        },
        origin: parse_col(EventOrigin::parse(&r.origin), "events", "origin", &r.origin)?,
        ownership: parse_col(
            EventOwnership::parse(&r.ownership),
            "events",
            "ownership",
            &r.ownership,
        )?,
        calendar_source_id: r.calendar_source_id.map(SourceId),
        ical_uid: r.ical_uid,
        ical_sequence: r.ical_sequence,
        raw_ical: r.raw_ical,
        federate: r.federate,
        created_at: r.created_at,
        updated_at: r.updated_at,
    })
}

fn recurrence_parts(
    rec: &Option<Recurrence>,
) -> (Option<&str>, &[DateTime<Utc>], &[DateTime<Utc>]) {
    match rec {
        Some(r) => (Some(r.rrule.as_str()), &r.exdates, &r.rdates),
        None => (None, &[], &[]),
    }
}

/// Repository for canonical events. All methods take a live connection
/// (`&mut PgConnection`), so they compose into caller-owned transactions.
pub struct EventRepo;

impl EventRepo {
    /// Creates a locally owned event (origin `local`, ownership `owned`).
    pub async fn create(conn: &mut PgConnection, new: &NewEvent) -> Result<Event> {
        let (rrule, exdates, rdates) = recurrence_parts(&new.recurrence);
        let row = sqlx::query_as!(
            EventRow,
            r#"
            INSERT INTO events
                (title, description, timezone, dtstart, dtend,
                 rrule, exdates, rdates, location_name, location_address,
                 location_point, federate)
            VALUES
                ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10,
                 CASE WHEN $11::float8 IS NULL OR $12::float8 IS NULL THEN NULL
                      ELSE ST_SetSRID(ST_MakePoint($12::float8, $11::float8), 4326)::geography
                 END,
                 $13)
            RETURNING
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            "#,
            new.title,
            new.description,
            new.timezone,
            new.dtstart,
            new.dtend,
            rrule,
            exdates,
            rdates,
            new.location.name,
            new.location.address,
            new.location.latitude,
            new.location.longitude,
            new.federate,
        )
        .fetch_one(conn)
        .await?;
        into_event(row)
    }

    /// Creates a read-only mirror of an ingested VEVENT.
    pub async fn create_mirror(conn: &mut PgConnection, new: &NewMirrorEvent) -> Result<Event> {
        let (rrule, exdates, rdates) = recurrence_parts(&new.event.recurrence);
        let row = sqlx::query_as!(
            EventRow,
            r#"
            INSERT INTO events
                (title, description, timezone, dtstart, dtend,
                 rrule, exdates, rdates, location_name, location_address,
                 location_point, federate, status,
                 origin, ownership, calendar_source_id, ical_uid, ical_sequence, raw_ical)
            VALUES
                ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10,
                 CASE WHEN $11::float8 IS NULL OR $12::float8 IS NULL THEN NULL
                      ELSE ST_SetSRID(ST_MakePoint($12::float8, $11::float8), 4326)::geography
                 END,
                 $13, $14, 'ingested', 'mirror', $15, $16, $17, $18)
            RETURNING
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            "#,
            new.event.title,
            new.event.description,
            new.event.timezone,
            new.event.dtstart,
            new.event.dtend,
            rrule,
            exdates,
            rdates,
            new.event.location.name,
            new.event.location.address,
            new.event.location.latitude,
            new.event.location.longitude,
            new.event.federate,
            new.status.as_str(),
            new.source_id.0,
            new.ical_uid,
            new.ical_sequence,
            new.raw_ical.as_deref(),
        )
        .fetch_one(conn)
        .await?;
        into_event(row)
    }

    pub async fn get(conn: &mut PgConnection, id: EventId) -> Result<Event> {
        let row = sqlx::query_as!(
            EventRow,
            r#"
            SELECT
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            FROM events WHERE id = $1
            "#,
            id.0,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_event(row)
    }

    /// All events, ordered by series start.
    pub async fn list(conn: &mut PgConnection) -> Result<Vec<Event>> {
        let rows = sqlx::query_as!(
            EventRow,
            r#"
            SELECT
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            FROM events ORDER BY dtstart, id
            "#,
        )
        .fetch_all(conn)
        .await?;
        rows.into_iter().map(into_event).collect()
    }

    /// Events relevant to `[from, until)`: template times overlap the
    /// range, or the event recurs (a series may produce occurrences far
    /// past `dtend`; instance-level queries are the precise range path).
    pub async fn list_range(
        conn: &mut PgConnection,
        from: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> Result<Vec<Event>> {
        let rows = sqlx::query_as!(
            EventRow,
            r#"
            SELECT
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            FROM events
            WHERE (dtstart < $2 AND dtend > $1) OR rrule IS NOT NULL
            ORDER BY dtstart, id
            "#,
            from,
            until,
        )
        .fetch_all(conn)
        .await?;
        rows.into_iter().map(into_event).collect()
    }

    pub async fn list_by_source(conn: &mut PgConnection, source: SourceId) -> Result<Vec<Event>> {
        let rows = sqlx::query_as!(
            EventRow,
            r#"
            SELECT
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            FROM events WHERE calendar_source_id = $1 ORDER BY dtstart, id
            "#,
            source.0,
        )
        .fetch_all(conn)
        .await?;
        rows.into_iter().map(into_event).collect()
    }

    /// Looks up a mirror-or-adopted event by its feed identity.
    pub async fn get_by_uid(
        conn: &mut PgConnection,
        source: SourceId,
        ical_uid: &str,
    ) -> Result<Option<Event>> {
        let row = sqlx::query_as!(
            EventRow,
            r#"
            SELECT
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            FROM events WHERE calendar_source_id = $1 AND ical_uid = $2
            "#,
            source.0,
            ical_uid,
        )
        .fetch_optional(conn)
        .await?;
        row.map(into_event).transpose()
    }

    /// Full-value update of an event's editable fields.
    pub async fn update(conn: &mut PgConnection, id: EventId, up: &EventUpdate) -> Result<Event> {
        let (rrule, exdates, rdates) = recurrence_parts(&up.recurrence);
        let row = sqlx::query_as!(
            EventRow,
            r#"
            UPDATE events SET
                title = $2, description = $3, timezone = $4,
                dtstart = $5, dtend = $6,
                rrule = $7, exdates = $8, rdates = $9,
                location_name = $10, location_address = $11,
                location_point =
                    CASE WHEN $12::float8 IS NULL OR $13::float8 IS NULL THEN NULL
                         ELSE ST_SetSRID(ST_MakePoint($13::float8, $12::float8), 4326)::geography
                    END,
                federate = $14, updated_at = now()
            WHERE id = $1
            RETURNING
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            "#,
            id.0,
            up.title,
            up.description,
            up.timezone,
            up.dtstart,
            up.dtend,
            rrule,
            exdates,
            rdates,
            up.location.name,
            up.location.address,
            up.location.latitude,
            up.location.longitude,
            up.federate,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_event(row)
    }

    /// Cancels the whole event (series). Instances are handled by the
    /// caller (regeneration marks them; the row is kept, never deleted).
    pub async fn cancel(conn: &mut PgConnection, id: EventId) -> Result<Event> {
        let row = sqlx::query_as!(
            EventRow,
            r#"
            UPDATE events SET status = 'cancelled', updated_at = now()
            WHERE id = $1
            RETURNING
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            "#,
            id.0,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_event(row)
    }

    /// Hard-deletes an event and (via FK cascade) its instances, RSVPs,
    /// links, and attachment associations.
    pub async fn delete(conn: &mut PgConnection, id: EventId) -> Result<()> {
        let res = sqlx::query!("DELETE FROM events WHERE id = $1", id.0)
            .execute(conn)
            .await?;
        if res.rows_affected() == 0 {
            return Err(StorageError::NotFound);
        }
        Ok(())
    }

    /// Adopts an ingested mirror: ownership `mirror` → `owned` (PRD §6.3).
    /// Invalid on local events; idempotence is the caller's call — a
    /// second adopt returns `InvalidState`.
    pub async fn adopt(conn: &mut PgConnection, id: EventId) -> Result<Event> {
        let row = sqlx::query_as!(
            EventRow,
            r#"
            UPDATE events SET ownership = 'owned', updated_at = now()
            WHERE id = $1 AND origin = 'ingested' AND ownership = 'mirror'
            RETURNING
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            "#,
            id.0,
        )
        .fetch_optional(&mut *conn)
        .await?;
        match row {
            Some(r) => into_event(r),
            None => {
                // Distinguish "gone" from "not adoptable".
                let exists = sqlx::query_scalar!(
                    r#"SELECT EXISTS(SELECT 1 FROM events WHERE id = $1) AS "e!""#,
                    id.0
                )
                .fetch_one(conn)
                .await?;
                if exists {
                    Err(StorageError::InvalidState(
                        "only ingested mirror events can be adopted".into(),
                    ))
                } else {
                    Err(StorageError::NotFound)
                }
            }
        }
    }

    /// Applies a sync update to a mirror. Returns `None` — without
    /// touching the row — when the event is no longer a mirror (adopted
    /// or otherwise owned): re-syncs never overwrite owned events.
    pub async fn update_mirror(
        conn: &mut PgConnection,
        source: SourceId,
        ical_uid: &str,
        up: &MirrorUpdate,
    ) -> Result<Option<Event>> {
        let (rrule, exdates, rdates) = recurrence_parts(&up.event.recurrence);
        let row = sqlx::query_as!(
            EventRow,
            r#"
            UPDATE events SET
                title = $3, description = $4, timezone = $5,
                dtstart = $6, dtend = $7,
                rrule = $8, exdates = $9, rdates = $10,
                location_name = $11, location_address = $12,
                location_point =
                    CASE WHEN $13::float8 IS NULL OR $14::float8 IS NULL THEN NULL
                         ELSE ST_SetSRID(ST_MakePoint($14::float8, $13::float8), 4326)::geography
                    END,
                federate = $15, status = $16,
                ical_sequence = $17, raw_ical = $18, updated_at = now()
            WHERE calendar_source_id = $1 AND ical_uid = $2 AND ownership = 'mirror'
            RETURNING
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            "#,
            source.0,
            ical_uid,
            up.event.title,
            up.event.description,
            up.event.timezone,
            up.event.dtstart,
            up.event.dtend,
            rrule,
            exdates,
            rdates,
            up.event.location.name,
            up.event.location.address,
            up.event.location.latitude,
            up.event.location.longitude,
            up.event.federate,
            up.status.as_str(),
            up.ical_sequence,
            up.raw_ical.as_deref(),
        )
        .fetch_optional(conn)
        .await?;
        row.map(into_event).transpose()
    }

    /// Cancels a mirror whose UID vanished from the feed. Owned (adopted)
    /// events are untouched and `None` is returned.
    pub async fn cancel_mirror(
        conn: &mut PgConnection,
        source: SourceId,
        ical_uid: &str,
    ) -> Result<Option<Event>> {
        let row = sqlx::query_as!(
            EventRow,
            r#"
            UPDATE events SET status = 'cancelled', updated_at = now()
            WHERE calendar_source_id = $1 AND ical_uid = $2 AND ownership = 'mirror'
            RETURNING
                id, title, description, timezone, dtstart, dtend,
                rrule, exdates, rdates, status, location_name, location_address,
                ST_Y(location_point::geometry) AS "latitude?: f64",
                ST_X(location_point::geometry) AS "longitude?: f64",
                origin, ownership, calendar_source_id, ical_uid, ical_sequence,
                raw_ical, federate, created_at, updated_at
            "#,
            source.0,
            ical_uid,
        )
        .fetch_optional(conn)
        .await?;
        row.map(into_event).transpose()
    }
}
