// SPDX-License-Identifier: AGPL-3.0-only

//! Rule → concrete occurrence times, bounded by the horizon.
//!
//! The `rrule` crate is used for RRULE mechanics only; EXDATE/RDATE
//! semantics are owned here (IMPLEMENTATION_PLAN §2). Expansion happens in
//! the event's IANA timezone so wall-clock times survive DST transitions:
//! a weekly 19:00 event stays at 19:00 local across the spring-forward and
//! fall-back boundaries, which means its UTC instant shifts with the
//! offset (DESIGN §10, the classic recurrence defect class).

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use chrono_tz::Tz as ChronoTz;
use domain::Event;

use crate::error::RecurrenceError;

/// Safety cap on the number of occurrences a single series may expand to
/// within the horizon. This is a defense against pathologically dense
/// rules (`FREQ=SECONDLY`), not a tuning knob; hitting it is an error, not
/// a truncation.
pub const MAX_EXPANSION: u16 = 10_000;

/// One concrete occurrence produced by expansion. `start` is the scheduled
/// instant under the rule — the value that becomes an instance's
/// `original_start` identity anchor when materialized (DESIGN §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Occurrence {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

/// Expand an event's schedule into ordered, de-duplicated occurrences from
/// the series start up to and including `horizon`.
///
/// - A non-recurring event (no rule) is a series of length one.
/// - RDATE instants are added, EXDATE instants removed, both matched on
///   UTC instants; EXDATE wins when an instant appears in both (RFC 5545).
/// - Every occurrence's end is `start + event.occurrence_duration()`.
/// - Nothing beyond `horizon` is ever produced: the horizon derives from
///   the feed window and is the single knob coupling the feed to the
///   materialized cache (DESIGN §5). An event wholly beyond the horizon
///   expands to nothing and materializes when the rolling horizon reaches
///   it.
pub fn expand(event: &Event, horizon: DateTime<Utc>) -> Result<Vec<Occurrence>, RecurrenceError> {
    let duration = event.occurrence_duration();

    let mut starts: Vec<DateTime<Utc>> = match &event.recurrence {
        None => vec![event.dtstart],
        Some(rec) => {
            let mut starts = if rec.rrule.trim().is_empty() {
                // Degenerate recurrence (RDATE-only series): the template
                // start plus the explicit addition dates below.
                vec![event.dtstart]
            } else {
                expand_rrule(event, &rec.rrule, horizon)?
            };
            starts.extend(rec.rdates.iter().copied());
            let exdates: HashSet<DateTime<Utc>> = rec.exdates.iter().copied().collect();
            starts.retain(|s| !exdates.contains(s));
            starts
        }
    };

    starts.sort_unstable();
    starts.dedup();
    starts.retain(|s| *s <= horizon);

    Ok(starts
        .into_iter()
        .map(|start| Occurrence {
            start,
            end: start + duration,
        })
        .collect())
}

/// Parse the event's timezone as chrono-tz.
pub(crate) fn event_tz(event: &Event) -> Result<ChronoTz, RecurrenceError> {
    event
        .timezone
        .parse::<ChronoTz>()
        .map_err(|_| RecurrenceError::InvalidTimezone(event.timezone.clone()))
}

fn expand_rrule(
    event: &Event,
    rule: &str,
    horizon: DateTime<Utc>,
) -> Result<Vec<DateTime<Utc>>, RecurrenceError> {
    let tz = rrule::Tz::Tz(event_tz(event)?);
    let dtstart = event.dtstart.with_timezone(&tz);

    let raw = rule.trim();
    let raw = raw.strip_prefix("RRULE:").unwrap_or(raw);
    let unvalidated: rrule::RRule<rrule::Unvalidated> = raw
        .parse()
        .map_err(|e: rrule::RRuleError| RecurrenceError::InvalidRule(e.to_string()))?;
    let validated = unvalidated
        .validate(dtstart)
        .map_err(|e| RecurrenceError::InvalidRule(e.to_string()))?;

    let set = rrule::RRuleSet::new(dtstart)
        .rrule(validated)
        .before(horizon.with_timezone(&tz));
    let result = set.all(MAX_EXPANSION);
    if result.limited {
        return Err(RecurrenceError::TooManyOccurrences { cap: MAX_EXPANSION });
    }

    Ok(result
        .dates
        .into_iter()
        .map(|d| d.with_timezone(&Utc))
        .collect())
}
