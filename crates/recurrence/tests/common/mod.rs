// SPDX-License-Identifier: AGPL-3.0-only

//! Shared builders for recurrence tests.
//!
//! Each test binary compiles this module independently; not every helper
//! is used by every binary.
#![allow(dead_code)]

use chrono::{DateTime, Duration, TimeZone, Utc};
use chrono_tz::Tz;
use domain::{
    Event, EventId, EventInstance, EventOrigin, EventOwnership, EventStatus, InstanceId,
    InstanceStatus, Location, Recurrence,
};
use recurrence::{NewOccurrence, RegenerationPlan};

/// A local wall-clock instant in `tz`, converted to UTC.
pub fn local(tz: &str, y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    let tz: Tz = tz.parse().unwrap();
    tz.with_ymd_and_hms(y, mo, d, h, mi, 0)
        .single()
        .unwrap_or_else(|| panic!("ambiguous or nonexistent local time {y}-{mo}-{d} {h}:{mi}"))
        .with_timezone(&Utc)
}

pub fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
}

/// An event starting at `dtstart` with a 2-hour duration.
pub fn event(tz: &str, dtstart: DateTime<Utc>, rrule: Option<&str>) -> Event {
    Event {
        id: EventId::new(),
        title: "Test Night".into(),
        description: String::new(),
        timezone: tz.into(),
        dtstart,
        dtend: dtstart + Duration::hours(2),
        recurrence: rrule.map(|r| Recurrence {
            rrule: r.into(),
            exdates: vec![],
            rdates: vec![],
        }),
        status: EventStatus::Scheduled,
        location: Location::default(),
        origin: EventOrigin::Local,
        ownership: EventOwnership::Owned,
        calendar_source_id: None,
        ical_uid: None,
        ical_sequence: None,
        raw_ical: None,
        federate: true,
        created_at: dtstart,
        updated_at: dtstart,
    }
}

/// Materialize a plan's creates into instances, as the writer (B4) would.
pub fn materialize(event: &Event, creates: &[NewOccurrence]) -> Vec<EventInstance> {
    creates
        .iter()
        .map(|c| EventInstance {
            id: InstanceId::new(),
            event_id: event.id,
            original_start: c.original_start,
            start: c.start,
            end: c.end,
            status: InstanceStatus::Scheduled,
            detached: false,
            title_override: None,
            description_override: None,
            created_at: event.created_at,
            updated_at: event.created_at,
        })
        .collect()
}

/// Assert an instance id appears nowhere in a plan.
pub fn assert_untouched(plan: &RegenerationPlan, id: InstanceId) {
    assert!(
        !plan.prunes.contains(&id),
        "instance {id} was pruned but must be preserved"
    );
    let in_updates = plan.updates.iter().any(|u| match u {
        recurrence::InstanceUpdate::Align { id: i, .. } => *i == id,
        recurrence::InstanceUpdate::MarkCancelled { id: i } => *i == id,
    });
    assert!(
        !in_updates,
        "instance {id} was updated but must be preserved"
    );
}
