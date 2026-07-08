// SPDX-License-Identifier: AGPL-3.0-only

//! Trust-scoped sanitization of ingested feed content (DESIGN §7).
//!
//! Connecting a source is a deliberate act of trust, but re-emitted
//! content is bounded so a compromised upstream cannot inject abusive
//! payloads: only the modeled fields flow through (`ical::ParsedEvent` is
//! already a projection — unknown properties stay in the raw provenance
//! copy and are never re-emitted), string and collection sizes are capped,
//! and attachments are never auto-forwarded (nothing here carries one).

use ical::ParsedEvent;

/// Cap on SUMMARY, in characters.
pub const MAX_TITLE_CHARS: usize = 512;
/// Cap on DESCRIPTION, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 65_536;
/// Cap on LOCATION, in characters.
pub const MAX_LOCATION_CHARS: usize = 512;
/// Cap on UID, in characters. A UID over the cap rejects the event —
/// identity cannot be truncated.
pub const MAX_UID_CHARS: usize = 1024;
/// Cap on the RRULE value, in characters; over the cap rejects the event.
pub const MAX_RRULE_CHARS: usize = 1024;
/// Cap on EXDATE/RDATE list lengths (each); excess entries are dropped.
pub const MAX_DATE_LIST: usize = 1000;
/// Cap on events accepted from one feed; excess events are dropped.
pub const MAX_EVENTS_PER_FEED: usize = 10_000;
/// Cap on one raw VEVENT's provenance copy, in bytes; over the cap
/// rejects the event as abusive.
pub const MAX_RAW_VEVENT_BYTES: usize = 262_144;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectedEvent {
    pub uid: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SanitizedFeed {
    pub events: Vec<ParsedEvent>,
    pub rejected: Vec<RejectedEvent>,
}

/// Applies the ingest bounds to a parsed feed.
pub fn sanitize_events(events: Vec<ParsedEvent>) -> SanitizedFeed {
    let mut out = SanitizedFeed::default();
    for (idx, mut ev) in events.into_iter().enumerate() {
        if idx >= MAX_EVENTS_PER_FEED {
            out.rejected.push(RejectedEvent {
                uid: ev.uid,
                reason: format!("feed exceeds {MAX_EVENTS_PER_FEED} events"),
            });
            continue;
        }
        if ev.uid.chars().count() > MAX_UID_CHARS {
            out.rejected.push(RejectedEvent {
                uid: truncate_chars(&ev.uid, 64),
                reason: format!("UID exceeds {MAX_UID_CHARS} chars"),
            });
            continue;
        }
        if ev.raw_vevent.len() > MAX_RAW_VEVENT_BYTES {
            out.rejected.push(RejectedEvent {
                uid: ev.uid,
                reason: format!("VEVENT exceeds {MAX_RAW_VEVENT_BYTES} bytes"),
            });
            continue;
        }
        if let Some(rec) = &ev.recurrence
            && rec.rrule.chars().count() > MAX_RRULE_CHARS
        {
            out.rejected.push(RejectedEvent {
                uid: ev.uid,
                reason: format!("RRULE exceeds {MAX_RRULE_CHARS} chars"),
            });
            continue;
        }

        ev.title = truncate_chars(&ev.title, MAX_TITLE_CHARS);
        ev.description = truncate_chars(&ev.description, MAX_DESCRIPTION_CHARS);
        ev.location_name = truncate_chars(&ev.location_name, MAX_LOCATION_CHARS);
        if let Some(rec) = &mut ev.recurrence {
            rec.exdates.truncate(MAX_DATE_LIST);
            rec.rdates.truncate(MAX_DATE_LIST);
        }
        out.events.push(ev);
    }
    out
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    s.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn parsed(uid: &str) -> ParsedEvent {
        ParsedEvent {
            uid: uid.into(),
            sequence: 0,
            title: "t".into(),
            description: "d".into(),
            timezone: "UTC".into(),
            dtstart: Utc::now(),
            dtend: Utc::now(),
            all_day: false,
            recurrence: None,
            status: domain::EventStatus::Scheduled,
            location_name: String::new(),
            recurrence_id: None,
            raw_vevent: "BEGIN:VEVENT\r\nEND:VEVENT\r\n".into(),
        }
    }

    #[test]
    fn oversized_title_is_truncated_on_char_boundary() {
        let mut ev = parsed("a@x");
        ev.title = "é".repeat(MAX_TITLE_CHARS + 50);
        let out = sanitize_events(vec![ev]);
        assert_eq!(out.rejected, vec![]);
        assert_eq!(out.events[0].title.chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn giant_description_is_truncated() {
        let mut ev = parsed("a@x");
        ev.description = "x".repeat(MAX_DESCRIPTION_CHARS * 2);
        let out = sanitize_events(vec![ev]);
        assert_eq!(
            out.events[0].description.chars().count(),
            MAX_DESCRIPTION_CHARS
        );
    }

    #[test]
    fn overlong_uid_rejects_the_event() {
        let ev = parsed(&"u".repeat(MAX_UID_CHARS + 1));
        let out = sanitize_events(vec![ev]);
        assert_eq!(out.events, vec![]);
        assert_eq!(out.rejected.len(), 1);
        assert!(out.rejected[0].reason.contains("UID"));
    }

    #[test]
    fn oversized_raw_vevent_rejects_the_event() {
        let mut ev = parsed("a@x");
        ev.raw_vevent = "y".repeat(MAX_RAW_VEVENT_BYTES + 1);
        let out = sanitize_events(vec![ev]);
        assert_eq!(out.events, vec![]);
        assert!(out.rejected[0].reason.contains("VEVENT"));
    }

    #[test]
    fn date_lists_are_capped() {
        let mut ev = parsed("a@x");
        ev.recurrence = Some(domain::Recurrence {
            rrule: "FREQ=DAILY".into(),
            exdates: vec![Utc::now(); MAX_DATE_LIST + 10],
            rdates: vec![],
        });
        let out = sanitize_events(vec![ev]);
        assert_eq!(
            out.events[0].recurrence.as_ref().unwrap().exdates.len(),
            MAX_DATE_LIST
        );
    }
}
