// SPDX-License-Identifier: AGPL-3.0-only

//! The pure sync-merge decision (PRD §6.3, DESIGN §3 "conditional
//! fetch-and-diff"): fetched feed content × existing events → a
//! [`SyncPlan`]. No I/O; the server applies the plan through storage.
//!
//! The ownership contract, exactly:
//!
//! - New UID → **create** a read-only mirror (origin `Ingested`, ownership
//!   `Mirror`, `federate` true — DESIGN §13 rejects default-off federation).
//! - Known UID, still a mirror, SEQUENCE advanced → **update**.
//! - Known UID, same-or-lower SEQUENCE → **skip** (stale).
//! - Known UID but adopted (`ownership == Owned`) → **skip**, always:
//!   re-syncs never clobber an adopted event, regardless of sequence.
//! - UID vanished from the feed → **cancel** the mirror; an adopted event
//!   survives untouched.

use std::collections::{BTreeMap, BTreeSet};

use chrono::Utc;
use ical::ParsedEvent;

/// One UID's components from a feed: the master VEVENT plus any
/// RECURRENCE-ID override components.
#[derive(Debug, Clone, PartialEq)]
pub struct FetchedSeries {
    pub master: ParsedEvent,
    /// Override components (RECURRENCE-ID set), carried as data; applying
    /// them to occurrence rows is the storage layer's concern.
    pub overrides: Vec<ParsedEvent>,
}

impl FetchedSeries {
    /// Builds the new mirror event for a **create** (PRD §6.3: mirrored,
    /// read-only, re-published under the organization).
    pub fn to_new_event(&self, source_id: domain::SourceId) -> domain::Event {
        let now = Utc::now();
        let mut event = domain::Event {
            id: domain::EventId::new(),
            title: String::new(),
            description: String::new(),
            timezone: "UTC".into(),
            dtstart: self.master.dtstart,
            dtend: self.master.dtend,
            recurrence: None,
            status: domain::EventStatus::Scheduled,
            location: domain::Location::default(),
            origin: domain::EventOrigin::Ingested,
            ownership: domain::EventOwnership::Mirror,
            calendar_source_id: Some(source_id),
            ical_uid: None,
            ical_sequence: None,
            raw_ical: None,
            // Connected sources are trusted to broadcast (DESIGN §7);
            // never default-off (DESIGN §13).
            federate: true,
            created_at: now,
            updated_at: now,
        };
        self.master.apply_to(&mut event);
        event
    }

    /// Applies an **update** onto an existing mirror, touching only
    /// content fields (identity/provenance/ownership stay put).
    pub fn apply_update(&self, event: &mut domain::Event) {
        self.master.apply_to(event);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MirrorUpdate {
    pub event_id: domain::EventId,
    pub series: FetchedSeries,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// The event was adopted into local ownership; sync never touches it.
    Adopted,
    /// Feed SEQUENCE is not greater than the stored one.
    StaleSequence,
    /// The UID vanished upstream but the event is adopted, so no cancel.
    VanishedButAdopted,
    /// A second master component claimed the same UID in one feed.
    DuplicateUid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedSync {
    pub uid: String,
    pub reason: SkipReason,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SyncPlan {
    pub creates: Vec<FetchedSeries>,
    pub updates: Vec<MirrorUpdate>,
    /// Mirrors whose UID vanished from the feed: cancel, don't delete
    /// (provenance preserved, DESIGN §5).
    pub cancels: Vec<domain::EventId>,
    pub skips: Vec<SkippedSync>,
}

/// Groups a sanitized feed's events by UID into series (master +
/// overrides). Override components without a master in the same feed are
/// dropped (nothing to attach them to).
pub fn group_by_uid(events: Vec<ParsedEvent>) -> (Vec<FetchedSeries>, Vec<SkippedSync>) {
    let mut masters: BTreeMap<String, FetchedSeries> = BTreeMap::new();
    let mut overrides: Vec<ParsedEvent> = Vec::new();
    let mut skips = Vec::new();

    for ev in events {
        if ev.recurrence_id.is_some() {
            overrides.push(ev);
        } else if masters.contains_key(&ev.uid) {
            skips.push(SkippedSync {
                uid: ev.uid.clone(),
                reason: SkipReason::DuplicateUid,
            });
        } else {
            masters.insert(
                ev.uid.clone(),
                FetchedSeries {
                    master: ev,
                    overrides: Vec::new(),
                },
            );
        }
    }
    for ov in overrides {
        if let Some(series) = masters.get_mut(&ov.uid) {
            series.overrides.push(ov);
        }
    }
    (masters.into_values().collect(), skips)
}

/// Computes the sync plan for one source. `existing` is every event
/// already associated with `source_id` (mirrors *and* adopted); events
/// from other sources or local events are ignored defensively.
pub fn plan_sync(
    source_id: domain::SourceId,
    fetched: Vec<FetchedSeries>,
    existing: &[domain::Event],
) -> SyncPlan {
    let mut plan = SyncPlan::default();

    let existing_by_uid: BTreeMap<&str, &domain::Event> = existing
        .iter()
        .filter(|e| e.calendar_source_id == Some(source_id))
        .filter_map(|e| e.ical_uid.as_deref().map(|uid| (uid, e)))
        .collect();

    let mut seen_uids: BTreeSet<String> = BTreeSet::new();

    for series in fetched {
        let uid = series.master.uid.clone();
        seen_uids.insert(uid.clone());
        match existing_by_uid.get(uid.as_str()) {
            None => plan.creates.push(series),
            Some(existing) if !existing.sync_may_overwrite() => {
                // Adopted: never overwritten, regardless of sequence.
                plan.skips.push(SkippedSync {
                    uid,
                    reason: SkipReason::Adopted,
                });
            }
            Some(existing) => {
                let stored_seq = existing.ical_sequence.unwrap_or(-1);
                if series.master.sequence > stored_seq {
                    plan.updates.push(MirrorUpdate {
                        event_id: existing.id,
                        series,
                    });
                } else {
                    plan.skips.push(SkippedSync {
                        uid,
                        reason: SkipReason::StaleSequence,
                    });
                }
            }
        }
    }

    for (uid, event) in existing_by_uid {
        if seen_uids.contains(uid) {
            continue;
        }
        if event.sync_may_overwrite() {
            if event.status != domain::EventStatus::Cancelled {
                plan.cancels.push(event.id);
            }
        } else {
            plan.skips.push(SkippedSync {
                uid: uid.to_owned(),
                reason: SkipReason::VanishedButAdopted,
            });
        }
    }

    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn parsed(uid: &str, sequence: i32) -> ParsedEvent {
        ParsedEvent {
            uid: uid.into(),
            sequence,
            title: format!("Event {uid} v{sequence}"),
            description: "desc".into(),
            timezone: "America/Los_Angeles".into(),
            dtstart: Utc.with_ymd_and_hms(2026, 3, 10, 19, 0, 0).unwrap(),
            dtend: Utc.with_ymd_and_hms(2026, 3, 10, 21, 0, 0).unwrap(),
            all_day: false,
            recurrence: None,
            status: domain::EventStatus::Scheduled,
            location_name: "Hall".into(),
            recurrence_id: None,
            raw_vevent: "BEGIN:VEVENT\r\nEND:VEVENT\r\n".into(),
        }
    }

    fn series(uid: &str, sequence: i32) -> FetchedSeries {
        FetchedSeries {
            master: parsed(uid, sequence),
            overrides: vec![],
        }
    }

    fn mirror(source: domain::SourceId, uid: &str, sequence: i32) -> domain::Event {
        let mut e = series(uid, sequence).to_new_event(source);
        e.ical_sequence = Some(sequence);
        e
    }

    fn adopted(source: domain::SourceId, uid: &str, sequence: i32) -> domain::Event {
        let mut e = mirror(source, uid, sequence);
        e.ownership = domain::EventOwnership::Owned;
        e.title = "Locally adopted title".into();
        e
    }

    #[test]
    fn initial_sync_creates_mirrors_with_correct_provenance() {
        let source = domain::SourceId::new();
        let plan = plan_sync(source, vec![series("a@x", 0), series("b@x", 2)], &[]);
        assert_eq!(plan.creates.len(), 2);
        assert!(plan.updates.is_empty() && plan.cancels.is_empty());

        let ev = plan.creates[0].to_new_event(source);
        assert_eq!(ev.origin, domain::EventOrigin::Ingested);
        assert_eq!(ev.ownership, domain::EventOwnership::Mirror);
        assert_eq!(ev.calendar_source_id, Some(source));
        assert!(ev.federate, "federation defaults ON (DESIGN §13)");
        assert_eq!(ev.ical_uid.as_deref(), Some("a@x"));
        assert!(ev.raw_ical.is_some());
    }

    #[test]
    fn advanced_sequence_updates_the_mirror() {
        let source = domain::SourceId::new();
        let existing = vec![mirror(source, "a@x", 1)];
        let plan = plan_sync(source, vec![series("a@x", 2)], &existing);
        assert_eq!(plan.updates.len(), 1);
        assert_eq!(plan.updates[0].event_id, existing[0].id);

        let mut ev = existing[0].clone();
        plan.updates[0].series.apply_update(&mut ev);
        assert_eq!(ev.title, "Event a@x v2");
        assert_eq!(ev.ical_sequence, Some(2));
        assert_eq!(ev.ownership, domain::EventOwnership::Mirror);
    }

    #[test]
    fn same_or_lower_sequence_is_skipped() {
        let source = domain::SourceId::new();
        let existing = vec![mirror(source, "a@x", 2)];
        let plan = plan_sync(
            source,
            vec![series("a@x", 2)], // same
            &existing,
        );
        assert!(plan.updates.is_empty());
        assert_eq!(plan.skips[0].reason, SkipReason::StaleSequence);

        let plan = plan_sync(source, vec![series("a@x", 1)], &existing); // lower
        assert!(plan.updates.is_empty());
    }

    #[test]
    fn adopted_event_is_never_clobbered_even_by_higher_sequence() {
        let source = domain::SourceId::new();
        let existing = vec![adopted(source, "a@x", 1)];
        let plan = plan_sync(source, vec![series("a@x", 99)], &existing);
        assert!(plan.updates.is_empty(), "adopted events are sync-immune");
        assert!(plan.creates.is_empty());
        assert_eq!(plan.skips[0].reason, SkipReason::Adopted);
    }

    #[test]
    fn vanished_uid_cancels_mirror_but_not_adopted() {
        let source = domain::SourceId::new();
        let gone_mirror = mirror(source, "gone@x", 0);
        let gone_adopted = adopted(source, "kept@x", 0);
        let existing = vec![gone_mirror.clone(), gone_adopted.clone()];

        let plan = plan_sync(source, vec![], &existing);
        assert_eq!(plan.cancels, vec![gone_mirror.id]);
        assert!(
            plan.skips
                .iter()
                .any(|s| s.uid == "kept@x" && s.reason == SkipReason::VanishedButAdopted)
        );
    }

    #[test]
    fn already_cancelled_mirror_is_not_recancelled() {
        let source = domain::SourceId::new();
        let mut gone = mirror(source, "gone@x", 0);
        gone.status = domain::EventStatus::Cancelled;
        let plan = plan_sync(source, vec![], &[gone]);
        assert!(plan.cancels.is_empty());
    }

    #[test]
    fn other_sources_events_are_ignored() {
        let source = domain::SourceId::new();
        let other = domain::SourceId::new();
        let foreign = mirror(other, "a@x", 0);
        let plan = plan_sync(source, vec![series("a@x", 1)], &[foreign]);
        // The foreign event neither matches (no update) nor cancels.
        assert_eq!(plan.creates.len(), 1);
        assert!(plan.cancels.is_empty());
    }

    #[test]
    fn overrides_group_under_their_master() {
        let mut ov = parsed("a@x", 1);
        ov.recurrence_id = Some(Utc.with_ymd_and_hms(2026, 3, 17, 19, 0, 0).unwrap());
        let (grouped, skips) = group_by_uid(vec![parsed("a@x", 1), ov]);
        assert_eq!(skips, vec![]);
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].overrides.len(), 1);
    }

    #[test]
    fn duplicate_master_uid_is_flagged() {
        let (grouped, skips) = group_by_uid(vec![parsed("a@x", 1), parsed("a@x", 2)]);
        assert_eq!(grouped.len(), 1);
        assert_eq!(skips[0].reason, SkipReason::DuplicateUid);
    }
}
