// SPDX-License-Identifier: AGPL-3.0-only

//! Regeneration reconciliation (DESIGN §5): the pure decision of how the
//! materialized occurrence cache changes when a series' rule changes,
//! computed in two passes.
//!
//! **Pass 1 — preserve detached overrides.** An occurrence that has been
//! individually moved, cancelled, customized, or has accreted RSVPs is a
//! *detached override*. It is preserved exactly as it stands: never
//! recomputed against the new rule, never pruned, never cancel-marked.
//! A detached override always wins over series regeneration; only an
//! explicit organizer reset returns it to rule control.
//!
//! **Pass 2 — materialize the rule around them.** Remaining scheduled
//! occurrences are matched to existing undetached instances by
//! `original_start` (their identity anchor), with a same-local-date
//! fallback so a plain time-of-day reschedule retargets the existing rows
//! (keeping their identities) instead of cancelling and recreating them.
//! Nights the rule no longer produces are **marked cancelled, not
//! deleted** — the calendar feed needs the retraction — and are revived if
//! a later rule change produces their instant again. Only occurrences that
//! have fallen outside the horizon, carry no attendees, and are not
//! detached are pruned.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz as ChronoTz;
use domain::{Event, EventInstance, FeedWindow, InstanceId, InstanceStatus};

use crate::error::RecurrenceError;
use crate::expand::{Occurrence, event_tz, expand};

/// A row to insert: a scheduled occurrence with no existing identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewOccurrence {
    /// Identity anchor: the scheduled instant under the current rule.
    pub original_start: DateTime<Utc>,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

/// A mutation of an existing undetached instance. Detached overrides never
/// appear here (pass 1 preserves them untouched).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceUpdate {
    /// Re-align the instance with the rule: retarget its times (and
    /// identity anchor) to the scheduled occurrence and set it back to
    /// `scheduled`. Emitted for duration changes, same-night time shifts,
    /// and revivals of previously rule-cancelled nights.
    Align {
        id: InstanceId,
        original_start: DateTime<Utc>,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    },
    /// The rule no longer produces this night: mark it cancelled, keep the
    /// row (feed retraction, provenance — DESIGN §5 "marked, not deleted").
    MarkCancelled { id: InstanceId },
}

/// The reconciliation outcome. Instances not mentioned anywhere are
/// preserved exactly as they stand (that is pass 1, not an omission).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegenerationPlan {
    pub creates: Vec<NewOccurrence>,
    pub updates: Vec<InstanceUpdate>,
    pub prunes: Vec<InstanceId>,
}

impl RegenerationPlan {
    /// True when regeneration would change nothing — the expected outcome
    /// of re-planning an unchanged series (idempotence).
    pub fn is_noop(&self) -> bool {
        self.creates.is_empty() && self.updates.is_empty() && self.prunes.is_empty()
    }

    /// The creates in bounded batches, so the writer can commit them in
    /// bounded transactions: a daily-forever series edited at the parent
    /// must not lock the events table during a rebuild (DESIGN §5).
    pub fn create_batches(&self, batch_size: usize) -> impl Iterator<Item = &[NewOccurrence]> {
        self.creates.chunks(batch_size.max(1))
    }
}

/// Compute the regeneration plan for one series.
///
/// `attendee_counts` maps instance ids to their RSVP counts; an instance
/// with attendees is treated as detached whether or not its flag is set,
/// per DESIGN §5 ("an occurrence that has accreted its own RSVPs or links
/// is a detached override") — a defensive second enforcement of the same
/// rule the write path applies.
///
/// The horizon comes exclusively from `feed_window.horizon(now)`: one
/// knob (DESIGN §5, acceptance §5.8).
pub fn plan_regeneration(
    event: &Event,
    existing: &[EventInstance],
    attendee_counts: &HashMap<InstanceId, u32>,
    now: DateTime<Utc>,
    feed_window: FeedWindow,
) -> Result<RegenerationPlan, RecurrenceError> {
    let horizon = feed_window.horizon(now);
    let scheduled = expand(event, horizon)?;
    let tz = event_tz(event)?;

    let has_attendees = |e: &EventInstance| attendee_counts.get(&e.id).copied().unwrap_or(0) > 0;

    // Pass 1: partition. Detached overrides (flagged, or attendee-carrying)
    // are preserved exactly; their identity anchors are occupied so pass 2
    // can never create a duplicate at the same instant.
    let mut occupied: HashSet<DateTime<Utc>> = HashSet::new();
    let mut undetached: Vec<&EventInstance> = Vec::new();
    for e in existing {
        if e.detached || has_attendees(e) {
            occupied.insert(e.original_start);
        } else {
            undetached.push(e);
        }
    }

    // Pass 2: materialize the current rule around the preserved overrides.
    let mut remaining: BTreeMap<DateTime<Utc>, Occurrence> = scheduled
        .iter()
        .filter(|o| !occupied.contains(&o.start))
        .map(|o| (o.start, *o))
        .collect();

    let mut updates = Vec::new();
    let mut prunes = Vec::new();

    // Exact-instant matching on the identity anchor.
    let mut unmatched: Vec<&EventInstance> = Vec::new();
    for e in undetached {
        match remaining.remove(&e.original_start) {
            Some(occ) => {
                if e.start != occ.start || e.end != occ.end || e.status != InstanceStatus::Scheduled
                {
                    updates.push(InstanceUpdate::Align {
                        id: e.id,
                        original_start: occ.start,
                        start: occ.start,
                        end: occ.end,
                    });
                }
            }
            None => unmatched.push(e),
        }
    }

    // Same-local-date fallback: a time-of-day reschedule keeps each
    // night's identity. Only unambiguous (one existing row, one scheduled
    // occurrence on that date) pairs retarget.
    let mut sched_by_date: HashMap<NaiveDate, Vec<DateTime<Utc>>> = HashMap::new();
    for start in remaining.keys() {
        sched_by_date
            .entry(local_date(*start, tz))
            .or_default()
            .push(*start);
    }
    let mut existing_by_date: HashMap<NaiveDate, Vec<&EventInstance>> = HashMap::new();
    for e in &unmatched {
        existing_by_date
            .entry(local_date(e.original_start, tz))
            .or_default()
            .push(e);
    }

    let mut leftovers: Vec<&EventInstance> = Vec::new();
    for (date, rows) in existing_by_date {
        let candidates = sched_by_date.get(&date).map(Vec::as_slice).unwrap_or(&[]);
        if let ([row], [candidate]) = (rows.as_slice(), candidates) {
            let occ = remaining
                .remove(candidate)
                .expect("candidate came from remaining");
            updates.push(InstanceUpdate::Align {
                id: row.id,
                original_start: occ.start,
                start: occ.start,
                end: occ.end,
            });
        } else {
            leftovers.extend(rows);
        }
    }

    // Nights the rule no longer produces: prune only outside the horizon
    // (attendee-free and undetached by construction here); otherwise mark
    // cancelled, keeping the row for feed retraction and provenance.
    for e in leftovers {
        if e.start > horizon {
            prunes.push(e.id);
        } else if e.status != InstanceStatus::Cancelled {
            updates.push(InstanceUpdate::MarkCancelled { id: e.id });
        }
    }

    let creates = remaining
        .into_values()
        .map(|o| NewOccurrence {
            original_start: o.start,
            start: o.start,
            end: o.end,
        })
        .collect();

    Ok(RegenerationPlan {
        creates,
        updates,
        prunes,
    })
}

fn local_date(instant: DateTime<Utc>, tz: ChronoTz) -> NaiveDate {
    instant.with_timezone(&tz).date_naive()
}
