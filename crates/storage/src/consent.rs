// SPDX-License-Identifier: AGPL-3.0-only

//! The append-only consent ledger (guardrail 7, ADR-002). This module
//! exposes exactly two operations: append and read. No update or delete
//! path exists here — and none exists at the database level either
//! (triggers reject UPDATE/DELETE/TRUNCATE).

use chrono::{DateTime, Utc};
use domain::{AttendeeId, ConsentAction, ConsentChannel, ConsentRecord};
use sqlx::PgConnection;

use crate::error::{Result, parse_col};

pub struct ConsentRepo;

impl ConsentRepo {
    /// Appends one consent entry, capturing the contact value at the
    /// moment of consent so the compliance record outlives the attendee
    /// row (ADR-002).
    pub async fn append(
        conn: &mut PgConnection,
        attendee: AttendeeId,
        channel: ConsentChannel,
        action: ConsentAction,
        contact_value: &str,
        source: &str,
    ) -> Result<ConsentRecord> {
        let row = sqlx::query!(
            r#"
            INSERT INTO consent_ledger (attendee_id, channel, action, contact_value, source)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING id, occurred_at
            "#,
            attendee.0,
            channel.as_str(),
            action.as_str(),
            contact_value,
            source,
        )
        .fetch_one(conn)
        .await?;
        Ok(ConsentRecord {
            id: row.id,
            attendee_id: attendee,
            channel,
            action,
            contact_value: contact_value.to_owned(),
            source: source.to_owned(),
            occurred_at: row.occurred_at,
        })
    }

    /// The full ledger for one attendee, oldest first.
    pub async fn list_for_attendee(
        conn: &mut PgConnection,
        attendee: AttendeeId,
    ) -> Result<Vec<ConsentRecord>> {
        struct Row {
            id: i64,
            attendee_id: uuid::Uuid,
            channel: String,
            action: String,
            contact_value: String,
            source: String,
            occurred_at: DateTime<Utc>,
        }
        let rows = sqlx::query_as!(
            Row,
            r#"
            SELECT id, attendee_id, channel, action, contact_value, source, occurred_at
            FROM consent_ledger WHERE attendee_id = $1 ORDER BY id
            "#,
            attendee.0,
        )
        .fetch_all(conn)
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(ConsentRecord {
                    id: r.id,
                    attendee_id: AttendeeId(r.attendee_id),
                    channel: parse_col(
                        ConsentChannel::parse(&r.channel),
                        "consent_ledger",
                        "channel",
                        &r.channel,
                    )?,
                    action: parse_col(
                        ConsentAction::parse(&r.action),
                        "consent_ledger",
                        "action",
                        &r.action,
                    )?,
                    contact_value: r.contact_value,
                    source: r.source,
                    occurred_at: r.occurred_at,
                })
            })
            .collect()
    }
}
