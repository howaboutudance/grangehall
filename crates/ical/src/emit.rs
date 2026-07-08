// SPDX-License-Identifier: AGPL-3.0-only

//! Outbound direction: domain events + occurrences → VCALENDAR text.

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use icalendar::{
    Calendar, CalendarDateTime, Component, DatePerhapsTime, Event as IcalEvent, EventLike,
    EventStatus as IcalStatus, Property,
};

/// Emits the subscription feed: one VCALENDAR carrying every given event
/// with its materialized occurrences. The caller bounds the instance set
/// by the published window (`domain::FeedWindow`) — the emitter renders
/// exactly what it is given (DESIGN §5: the horizon is the feed window).
pub fn emit_feed(
    items: &[(&domain::Event, &[domain::EventInstance])],
    calendar_name: Option<&str>,
) -> String {
    let mut cal = Calendar::new();
    if let Some(name) = calendar_name {
        cal.name(name);
    }
    for (event, instances) in items {
        push_event(&mut cal, event, instances);
    }
    cal.to_string()
}

/// Emits the per-event download: one VCALENDAR for a single event/series
/// (PRD §6.2 "individual events can be downloaded").
pub fn emit_event(event: &domain::Event, instances: &[domain::EventInstance]) -> String {
    let mut cal = Calendar::new();
    push_event(&mut cal, event, instances);
    cal.to_string()
}

fn push_event(cal: &mut Calendar, event: &domain::Event, instances: &[domain::EventInstance]) {
    let uid = event
        .ical_uid
        .clone()
        .unwrap_or_else(|| event.id.to_string());
    let tz: Option<Tz> = event.timezone.parse().ok().filter(|t| *t != Tz::UTC);
    let sequence = event.ical_sequence.unwrap_or(0).max(0) as u32;

    if event.recurrence.is_none() {
        // A series of length one: the single occurrence's effective state
        // is the VEVENT.
        let single = instances.first();
        let mut ev = base_vevent(event, &uid, sequence, tz);
        let (start, end) = single
            .map(|i| (i.start, i.end))
            .unwrap_or((event.dtstart, event.dtend));
        ev.starts(zoned(start, tz)).ends(zoned(end, tz));
        if let Some(inst) = single {
            ev.summary(inst.effective_title(event))
                .description(inst.effective_description(event));
            set_status(&mut ev, combined_status(event, inst));
        }
        cal.push(ev.done());
        return;
    }

    // Series parent: the rule is the truth (DESIGN §5).
    let rec = event.recurrence.as_ref().expect("checked above");
    let mut parent = base_vevent(event, &uid, sequence, tz);
    parent
        .starts(zoned(event.dtstart, tz))
        .ends(zoned(event.dtend, tz));
    parent.add_property("RRULE", &rec.rrule);
    if !rec.exdates.is_empty() {
        parent.add_multi_property("EXDATE", &utc_list(&rec.exdates));
    }
    if !rec.rdates.is_empty() {
        parent.add_multi_property("RDATE", &utc_list(&rec.rdates));
    }
    cal.push(parent.done());

    // Detached overrides: separate VEVENTs keyed by RECURRENCE-ID so
    // subscribed apps apply the per-occurrence change (DESIGN §5).
    for inst in instances.iter().filter(|i| i.detached || i.has_override()) {
        let mut ev = base_vevent(event, &uid, sequence, tz);
        ev.starts(zoned(inst.start, tz)).ends(zoned(inst.end, tz));
        ev.summary(inst.effective_title(event))
            .description(inst.effective_description(event));
        ev.append_property(recurrence_id_property(inst.original_start, tz));
        set_status(&mut ev, combined_status(event, inst));
        cal.push(ev.done());
    }
}

fn base_vevent(event: &domain::Event, uid: &str, sequence: u32, _tz: Option<Tz>) -> IcalEvent {
    let mut ev = IcalEvent::new();
    ev.uid(uid)
        .sequence(sequence)
        .summary(&event.title)
        .timestamp(event.updated_at);
    if !event.description.is_empty() {
        ev.description(&event.description);
    }
    if !event.location.name.is_empty() {
        ev.location(&event.location.name);
    }
    set_status(
        &mut ev,
        match event.status {
            domain::EventStatus::Cancelled => IcalStatus::Cancelled,
            domain::EventStatus::Scheduled => IcalStatus::Confirmed,
        },
    );
    ev
}

fn combined_status(event: &domain::Event, inst: &domain::EventInstance) -> IcalStatus {
    if event.status == domain::EventStatus::Cancelled
        || inst.status == domain::InstanceStatus::Cancelled
    {
        IcalStatus::Cancelled
    } else {
        IcalStatus::Confirmed
    }
}

fn set_status(ev: &mut IcalEvent, status: IcalStatus) {
    ev.remove_property("STATUS");
    ev.status(status);
}

/// UTC instant → the event zone's wall time (TZID form), or UTC 'Z' form
/// when the event zone is UTC/unknown.
fn zoned(instant: DateTime<Utc>, tz: Option<Tz>) -> DatePerhapsTime {
    match tz {
        Some(tz) => DatePerhapsTime::DateTime(CalendarDateTime::WithTimezone {
            date_time: instant.with_timezone(&tz).naive_local(),
            tzid: tz.name().to_owned(),
        }),
        None => DatePerhapsTime::DateTime(CalendarDateTime::Utc(instant)),
    }
}

fn recurrence_id_property(original_start: DateTime<Utc>, tz: Option<Tz>) -> Property {
    match tz {
        Some(tz) => Property::new(
            "RECURRENCE-ID",
            original_start
                .with_timezone(&tz)
                .format("%Y%m%dT%H%M%S")
                .to_string(),
        )
        .add_parameter("TZID", tz.name())
        .done(),
        None => Property::new(
            "RECURRENCE-ID",
            original_start.format("%Y%m%dT%H%M%SZ").to_string(),
        ),
    }
}

fn utc_list(dates: &[DateTime<Utc>]) -> String {
    dates
        .iter()
        .map(|d| d.format("%Y%m%dT%H%M%SZ").to_string())
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_feed;
    use chrono::TimeZone;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn sample_event(recurrence: Option<domain::Recurrence>) -> domain::Event {
        domain::Event {
            id: domain::EventId::new(),
            title: "Rope Lab".into(),
            description: "Bring rope, please".into(),
            timezone: "America/Los_Angeles".into(),
            dtstart: utc("2026-01-07T03:00:00Z"), // Tue 19:00 PT
            dtend: utc("2026-01-07T05:00:00Z"),
            recurrence,
            status: domain::EventStatus::Scheduled,
            location: domain::Location {
                name: "The Hall".into(),
                ..Default::default()
            },
            origin: domain::EventOrigin::Local,
            ownership: domain::EventOwnership::Owned,
            calendar_source_id: None,
            ical_uid: None,
            ical_sequence: Some(2),
            raw_ical: None,
            federate: true,
            created_at: Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
            updated_at: Utc.with_ymd_and_hms(2026, 1, 2, 0, 0, 0).unwrap(),
        }
    }

    fn instance(
        event: &domain::Event,
        original_start: &str,
        start: &str,
        end: &str,
    ) -> domain::EventInstance {
        domain::EventInstance {
            id: domain::InstanceId::new(),
            event_id: event.id,
            original_start: utc(original_start),
            start: utc(start),
            end: utc(end),
            status: domain::InstanceStatus::Scheduled,
            detached: false,
            title_override: None,
            description_override: None,
            created_at: event.created_at,
            updated_at: event.updated_at,
        }
    }

    #[test]
    fn feed_round_trips_recurring_event_semantics() {
        let event = sample_event(Some(domain::Recurrence {
            rrule: "FREQ=WEEKLY;BYDAY=TU".into(),
            exdates: vec![utc("2026-01-21T03:00:00Z")],
            rdates: vec![],
        }));
        // A moved night (detached override) and a cancelled night.
        let mut moved = instance(
            &event,
            "2026-01-14T03:00:00Z",
            "2026-01-15T04:00:00Z",
            "2026-01-15T06:00:00Z",
        );
        moved.detached = true;
        moved.title_override = Some("Rope Lab (special)".into());
        let mut cancelled = instance(
            &event,
            "2026-01-28T03:00:00Z",
            "2026-01-28T03:00:00Z",
            "2026-01-28T05:00:00Z",
        );
        cancelled.detached = true;
        cancelled.status = domain::InstanceStatus::Cancelled;

        let ics = emit_feed(
            &[(&event, &[moved.clone(), cancelled.clone()])],
            Some("Test Cal"),
        );

        let feed = parse_feed(&ics).unwrap();
        assert_eq!(feed.skipped, vec![]);
        assert_eq!(feed.events.len(), 3, "parent + two overrides:\n{ics}");

        let parent = feed
            .events
            .iter()
            .find(|e| e.recurrence_id.is_none())
            .unwrap();
        assert_eq!(parent.title, "Rope Lab");
        assert_eq!(parent.timezone, "America/Los_Angeles");
        assert_eq!(parent.dtstart, event.dtstart);
        assert_eq!(parent.dtend, event.dtend);
        assert_eq!(parent.sequence, 2);
        let rec = parent.recurrence.as_ref().unwrap();
        assert_eq!(rec.rrule, "FREQ=WEEKLY;BYDAY=TU");
        assert_eq!(rec.exdates, vec![utc("2026-01-21T03:00:00Z")]);

        let re_moved = feed
            .events
            .iter()
            .find(|e| e.recurrence_id == Some(moved.original_start))
            .unwrap();
        assert_eq!(re_moved.dtstart, moved.start);
        assert_eq!(re_moved.title, "Rope Lab (special)");
        assert_eq!(re_moved.status, domain::EventStatus::Scheduled);

        let re_cancelled = feed
            .events
            .iter()
            .find(|e| e.recurrence_id == Some(cancelled.original_start))
            .unwrap();
        assert_eq!(re_cancelled.status, domain::EventStatus::Cancelled);
    }

    #[test]
    fn single_event_uses_instance_effective_state() {
        let event = sample_event(None);
        let mut inst = instance(
            &event,
            "2026-01-07T03:00:00Z",
            "2026-01-08T03:00:00Z", // moved a day
            "2026-01-08T05:00:00Z",
        );
        inst.detached = true;

        let ics = emit_event(&event, &[inst.clone()]);
        let feed = parse_feed(&ics).unwrap();
        assert_eq!(feed.events.len(), 1);
        assert_eq!(feed.events[0].dtstart, inst.start);
        assert!(feed.events[0].recurrence.is_none());
    }

    #[test]
    fn ingested_uid_and_sequence_are_preserved() {
        let mut event = sample_event(None);
        event.ical_uid = Some("orig-uid@upstream".into());
        event.ical_sequence = Some(7);
        let ics = emit_event(&event, &[]);
        let feed = parse_feed(&ics).unwrap();
        assert_eq!(feed.events[0].uid, "orig-uid@upstream");
        assert_eq!(feed.events[0].sequence, 7);
    }

    #[test]
    fn cancelled_event_emits_cancelled_status() {
        let mut event = sample_event(None);
        event.status = domain::EventStatus::Cancelled;
        let ics = emit_event(&event, &[]);
        assert!(ics.contains("STATUS:CANCELLED"));
    }

    #[test]
    fn domain_round_trip_preserves_meaning_via_apply_to() {
        let original = sample_event(Some(domain::Recurrence {
            rrule: "FREQ=WEEKLY;BYDAY=TU;COUNT=10".into(),
            exdates: vec![utc("2026-01-21T03:00:00Z")],
            rdates: vec![utc("2026-03-01T03:00:00Z")],
        }));
        let ics = emit_event(&original, &[]);
        let parsed = parse_feed(&ics).unwrap();
        let mut hydrated = original.clone();
        parsed.events[0].apply_to(&mut hydrated);

        assert_eq!(hydrated.title, original.title);
        assert_eq!(hydrated.description, original.description);
        assert_eq!(hydrated.timezone, original.timezone);
        assert_eq!(hydrated.dtstart, original.dtstart);
        assert_eq!(hydrated.dtend, original.dtend);
        assert_eq!(hydrated.recurrence, original.recurrence);
        assert_eq!(hydrated.status, original.status);
        assert_eq!(hydrated.location.name, original.location.name);
    }
}
