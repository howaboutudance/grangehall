// SPDX-License-Identifier: AGPL-3.0-only

//! RSVP persistence: the attendee pending→confirmed state machine
//! (DESIGN §6.2) and single-use magic links, hashed at rest (DESIGN §5).
//!
//! The two read paths (guardrail 4) are distinct methods returning
//! distinct shapes: `public_attendance` returns `PublicAttendee` — a type
//! with no contact fields — and filters to confirmed rows in SQL;
//! `list_contacts` returns the full `Attendee` and is only ever called
//! from the authenticated organizer surface.

use chrono::{DateTime, Duration, Utc};
use domain::{
    Attendee, AttendeeId, InstanceId, MagicLink, MagicLinkId, MagicLinkPurpose, PublicAttendance,
    PublicAttendee, RsvpState, RsvpStatus,
};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::{Result, StorageError, parse_col};
use crate::{generate_token, token_hash};

/// A new guest RSVP; always created `pending` (DESIGN §6.2).
#[derive(Debug, Clone)]
pub struct NewAttendee {
    pub instance_id: InstanceId,
    pub alias: String,
    /// Required contact channel (PRD §6.5).
    pub email: String,
    pub phone: Option<String>,
    pub status: RsvpStatus,
    pub email_notifications_opt_in: bool,
    pub sms_notifications_opt_in: bool,
}

/// Guest self-service edit; `None` leaves a field unchanged.
/// `phone: Some(None)` clears the phone.
#[derive(Debug, Clone, Default)]
pub struct SelfUpdate {
    pub alias: Option<String>,
    pub status: Option<RsvpStatus>,
    pub phone: Option<Option<String>>,
    pub email_notifications_opt_in: Option<bool>,
    pub sms_notifications_opt_in: Option<bool>,
}

struct AttendeeRow {
    id: Uuid,
    instance_id: Uuid,
    alias: String,
    email: String,
    phone: Option<String>,
    phone_verified: bool,
    rsvp_status: String,
    state: String,
    email_notifications_opt_in: bool,
    sms_notifications_opt_in: bool,
    created_at: DateTime<Utc>,
    confirmed_at: Option<DateTime<Utc>>,
    updated_at: DateTime<Utc>,
}

fn into_attendee(r: AttendeeRow) -> Result<Attendee> {
    Ok(Attendee {
        id: AttendeeId(r.id),
        instance_id: InstanceId(r.instance_id),
        alias: r.alias,
        email: r.email,
        phone: r.phone,
        phone_verified: r.phone_verified,
        status: parse_col(
            RsvpStatus::parse(&r.rsvp_status),
            "attendees",
            "rsvp_status",
            &r.rsvp_status,
        )?,
        state: parse_col(RsvpState::parse(&r.state), "attendees", "state", &r.state)?,
        email_notifications_opt_in: r.email_notifications_opt_in,
        sms_notifications_opt_in: r.sms_notifications_opt_in,
        created_at: r.created_at,
        confirmed_at: r.confirmed_at,
        updated_at: r.updated_at,
    })
}

pub struct AttendeeRepo;

impl AttendeeRepo {
    /// Creates a pending RSVP. Pending rows never appear in public counts
    /// and hold no capacity (DESIGN §6.2).
    pub async fn create(conn: &mut PgConnection, new: &NewAttendee) -> Result<Attendee> {
        let row = sqlx::query_as!(
            AttendeeRow,
            r#"
            INSERT INTO attendees
                (instance_id, alias, email, phone, rsvp_status,
                 email_notifications_opt_in, sms_notifications_opt_in)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING
                id, instance_id, alias, email::text AS "email!", phone, phone_verified,
                rsvp_status, state, email_notifications_opt_in, sms_notifications_opt_in,
                created_at, confirmed_at, updated_at
            "#,
            new.instance_id.0,
            new.alias,
            new.email as _,
            new.phone.as_deref(),
            new.status.as_str(),
            new.email_notifications_opt_in,
            new.sms_notifications_opt_in,
        )
        .fetch_one(conn)
        .await?;
        into_attendee(row)
    }

    pub async fn get(conn: &mut PgConnection, id: AttendeeId) -> Result<Attendee> {
        let row = sqlx::query_as!(
            AttendeeRow,
            r#"
            SELECT
                id, instance_id, alias, email::text AS "email!", phone, phone_verified,
                rsvp_status, state, email_notifications_opt_in, sms_notifications_opt_in,
                created_at, confirmed_at, updated_at
            FROM attendees WHERE id = $1
            "#,
            id.0,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_attendee(row)
    }

    /// pending → confirmed. Idempotent: confirming a confirmed RSVP keeps
    /// the original `confirmed_at`.
    pub async fn confirm(conn: &mut PgConnection, id: AttendeeId) -> Result<Attendee> {
        let row = sqlx::query_as!(
            AttendeeRow,
            r#"
            UPDATE attendees
            SET state = 'confirmed',
                confirmed_at = COALESCE(confirmed_at, now()),
                updated_at = now()
            WHERE id = $1
            RETURNING
                id, instance_id, alias, email::text AS "email!", phone, phone_verified,
                rsvp_status, state, email_notifications_opt_in, sms_notifications_opt_in,
                created_at, confirmed_at, updated_at
            "#,
            id.0,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_attendee(row)
    }

    /// Guest self-service edit via magic link (DESIGN §6.2).
    pub async fn self_update(
        conn: &mut PgConnection,
        id: AttendeeId,
        up: &SelfUpdate,
    ) -> Result<Attendee> {
        let row = sqlx::query_as!(
            AttendeeRow,
            r#"
            UPDATE attendees SET
                alias = COALESCE($2, alias),
                rsvp_status = COALESCE($3, rsvp_status),
                phone = CASE WHEN $4 THEN $5 ELSE phone END,
                email_notifications_opt_in = COALESCE($6, email_notifications_opt_in),
                sms_notifications_opt_in = COALESCE($7, sms_notifications_opt_in),
                updated_at = now()
            WHERE id = $1
            RETURNING
                id, instance_id, alias, email::text AS "email!", phone, phone_verified,
                rsvp_status, state, email_notifications_opt_in, sms_notifications_opt_in,
                created_at, confirmed_at, updated_at
            "#,
            id.0,
            up.alias.as_deref(),
            up.status.map(RsvpStatus::as_str),
            up.phone.is_some(),
            up.phone.as_ref().and_then(|p| p.as_deref()),
            up.email_notifications_opt_in,
            up.sms_notifications_opt_in,
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        into_attendee(row)
    }

    /// Guest self-cancel: the RSVP row is deleted (its consent-ledger
    /// entries survive by design — ADR-002, no foreign key).
    pub async fn delete(conn: &mut PgConnection, id: AttendeeId) -> Result<()> {
        let res = sqlx::query!("DELETE FROM attendees WHERE id = $1", id.0)
            .execute(conn)
            .await?;
        if res.rows_affected() == 0 {
            return Err(StorageError::NotFound);
        }
        Ok(())
    }

    /// THE PUBLIC ATTENDANCE PATH (guardrail 4): aliases and aggregate
    /// counts of CONFIRMED rows only. Returns `PublicAttendee` — a type
    /// structurally incapable of carrying contact fields; the SQL never
    /// selects them.
    pub async fn public_attendance(
        conn: &mut PgConnection,
        instance: InstanceId,
    ) -> Result<(Vec<PublicAttendee>, PublicAttendance)> {
        let rows = sqlx::query!(
            r#"
            SELECT alias, rsvp_status
            FROM attendees
            WHERE instance_id = $1 AND state = 'confirmed'
            ORDER BY created_at, id
            "#,
            instance.0,
        )
        .fetch_all(conn)
        .await?;

        let mut attendees = Vec::with_capacity(rows.len());
        let mut counts = PublicAttendance::default();
        for r in rows {
            let status = parse_col(
                RsvpStatus::parse(&r.rsvp_status),
                "attendees",
                "rsvp_status",
                &r.rsvp_status,
            )?;
            match status {
                RsvpStatus::Going => counts.going += 1,
                RsvpStatus::Maybe => counts.maybe += 1,
                RsvpStatus::Waitlisted => counts.waitlisted += 1,
                RsvpStatus::NotGoing => {}
            }
            attendees.push(PublicAttendee {
                alias: r.alias,
                status,
            });
        }
        Ok((attendees, counts))
    }

    /// THE ORGANIZER CONTACT PATH: full attendee records including contact
    /// fields. Callers must hold an authenticated session (enforced at the
    /// server boundary).
    pub async fn list_contacts(
        conn: &mut PgConnection,
        instance: InstanceId,
    ) -> Result<Vec<Attendee>> {
        let rows = sqlx::query_as!(
            AttendeeRow,
            r#"
            SELECT
                id, instance_id, alias, email::text AS "email!", phone, phone_verified,
                rsvp_status, state, email_notifications_opt_in, sms_notifications_opt_in,
                created_at, confirmed_at, updated_at
            FROM attendees WHERE instance_id = $1
            ORDER BY created_at, id
            "#,
            instance.0,
        )
        .fetch_all(conn)
        .await?;
        rows.into_iter().map(into_attendee).collect()
    }

    /// Purges pending RSVPs older than `ttl` (DESIGN §6.2 "purged after a
    /// bounded timeout"). Their magic links go with them (FK cascade);
    /// their consent-ledger entries remain (ADR-002). Returns the number
    /// purged.
    pub async fn purge_expired_pending(
        conn: &mut PgConnection,
        now: DateTime<Utc>,
        ttl: Duration,
    ) -> Result<u64> {
        let cutoff = now - ttl;
        let res = sqlx::query!(
            "DELETE FROM attendees WHERE state = 'pending' AND created_at < $1",
            cutoff,
        )
        .execute(conn)
        .await?;
        Ok(res.rows_affected())
    }
}

pub struct MagicLinkRepo;

impl MagicLinkRepo {
    /// Issues a fresh single-use token for `attendee`/`purpose`, storing
    /// only its hash. Returns the plaintext token — it exists only in the
    /// emailed link (and this return value); it is never at rest.
    pub async fn issue(
        conn: &mut PgConnection,
        attendee: AttendeeId,
        purpose: MagicLinkPurpose,
        ttl: Duration,
    ) -> Result<String> {
        let token = generate_token();
        let hash = token_hash(&token);
        sqlx::query!(
            r#"
            INSERT INTO magic_links (attendee_id, purpose, token_hash, expires_at)
            VALUES ($1, $2, $3, now() + $4)
            "#,
            attendee.0,
            purpose.as_str(),
            &hash,
            sqlx::postgres::types::PgInterval::try_from(ttl.to_std().unwrap_or_default())
                .map_err(|e| StorageError::InvalidState(format!("bad magic-link ttl: {e}")))?,
        )
        .execute(conn)
        .await?;
        Ok(token)
    }

    /// Resolves a presented token to its usable (unused, unexpired) link
    /// record, or `NotFound`. Does not consume it.
    pub async fn lookup(
        conn: &mut PgConnection,
        token: &str,
        purpose: MagicLinkPurpose,
    ) -> Result<MagicLink> {
        let hash = token_hash(token);
        let row = sqlx::query!(
            r#"
            SELECT id, attendee_id, purpose, token_hash, expires_at, used_at, created_at
            FROM magic_links
            WHERE token_hash = $1 AND purpose = $2
              AND used_at IS NULL AND expires_at > now()
            "#,
            &hash,
            purpose.as_str(),
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        Ok(MagicLink {
            id: MagicLinkId(row.id),
            attendee_id: AttendeeId(row.attendee_id),
            purpose: parse_col(
                MagicLinkPurpose::parse(&row.purpose),
                "magic_links",
                "purpose",
                &row.purpose,
            )?,
            token_hash: row.token_hash,
            expires_at: row.expires_at,
            used_at: row.used_at,
            created_at: row.created_at,
        })
    }

    /// Atomically consumes a usable token: marks it used and returns its
    /// link record, or `NotFound` when absent/used/expired. The single
    /// UPDATE-with-guard makes double-spend racing two requests impossible.
    pub async fn consume(
        conn: &mut PgConnection,
        token: &str,
        purpose: MagicLinkPurpose,
    ) -> Result<MagicLink> {
        let hash = token_hash(token);
        let row = sqlx::query!(
            r#"
            UPDATE magic_links SET used_at = now()
            WHERE token_hash = $1 AND purpose = $2
              AND used_at IS NULL AND expires_at > now()
            RETURNING id, attendee_id, purpose, token_hash, expires_at, used_at, created_at
            "#,
            &hash,
            purpose.as_str(),
        )
        .fetch_optional(conn)
        .await?
        .ok_or(StorageError::NotFound)?;
        Ok(MagicLink {
            id: MagicLinkId(row.id),
            attendee_id: AttendeeId(row.attendee_id),
            purpose: parse_col(
                MagicLinkPurpose::parse(&row.purpose),
                "magic_links",
                "purpose",
                &row.purpose,
            )?,
            token_hash: row.token_hash,
            expires_at: row.expires_at,
            used_at: row.used_at,
            created_at: row.created_at,
        })
    }
}
