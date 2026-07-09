// SPDX-License-Identifier: AGPL-3.0-only

//! Shared fixtures for the storage integration tests.
//!
//! Each test binary compiles its own copy, so a helper unused by one
//! binary is expected.
#![allow(dead_code)]

use chrono::{DateTime, Duration, Utc};
use domain::{InstanceId, Location};
use sqlx::PgConnection;
use storage::{EventRepo, InstanceRepo, NewEvent, NewInstanceRow};

pub fn t(rfc3339: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(rfc3339)
        .unwrap()
        .with_timezone(&Utc)
}

pub fn new_event(title: &str, start: DateTime<Utc>) -> NewEvent {
    NewEvent {
        title: title.into(),
        description: String::new(),
        timezone: "America/Los_Angeles".into(),
        dtstart: start,
        dtend: start + Duration::hours(2),
        recurrence: None,
        location: Location::default(),
        federate: true,
    }
}

/// One non-recurring event with one materialized occurrence; returns the
/// occurrence's id (the thing RSVPs attach to).
pub async fn single_instance(conn: &mut PgConnection) -> InstanceId {
    let start = t("2026-08-01T19:00:00Z");
    let event = EventRepo::create(conn, &new_event("open mic", start))
        .await
        .unwrap();
    let created = InstanceRepo::create_batch(
        conn,
        &[NewInstanceRow {
            event_id: event.id,
            original_start: start,
            start,
            end: start + Duration::hours(2),
        }],
    )
    .await
    .unwrap();
    created[0].id
}
