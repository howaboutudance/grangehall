// SPDX-License-Identifier: AGPL-3.0-only

//! Reconciliation unit tests: the DESIGN §5 two-pass rule — detached
//! overrides always win over series regeneration; removed nights are
//! cancel-marked, never silently dropped; pruning only beyond the horizon.

mod common;

use std::collections::HashMap;

use chrono::Duration;
use common::{assert_untouched, event, local, materialize, utc};
use domain::{FeedWindow, InstanceStatus};
use recurrence::{InstanceUpdate, plan_regeneration};

const TZ: &str = "America/Los_Angeles";

fn window6() -> FeedWindow {
    FeedWindow::new(6)
}

fn no_attendees() -> HashMap<domain::InstanceId, u32> {
    HashMap::new()
}

#[test]
fn fresh_materialization_creates_everything() {
    let e = event(
        TZ,
        local(TZ, 2026, 1, 6, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=8"),
    );
    let now = utc(2026, 1, 1, 0, 0);
    let plan = plan_regeneration(&e, &[], &no_attendees(), now, window6()).unwrap();
    assert_eq!(plan.creates.len(), 8);
    assert!(plan.updates.is_empty());
    assert!(plan.prunes.is_empty());
    for c in &plan.creates {
        assert_eq!(c.start, c.original_start);
        assert_eq!(c.end, c.start + Duration::hours(2));
    }
}

#[test]
fn replanning_an_unchanged_series_is_a_noop() {
    let e = event(
        TZ,
        local(TZ, 2026, 1, 6, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=8"),
    );
    let now = utc(2026, 1, 1, 0, 0);
    let plan = plan_regeneration(&e, &[], &no_attendees(), now, window6()).unwrap();
    let instances = materialize(&e, &plan.creates);
    let again = plan_regeneration(&e, &instances, &no_attendees(), now, window6()).unwrap();
    assert!(
        again.is_noop(),
        "unchanged series must regenerate to a no-op: {again:?}"
    );
}

#[test]
fn detached_override_survives_a_series_reschedule() {
    // Weekly Tuesday; one night moved by the organizer (detached); series
    // then rescheduled to Wednesday. The moved night must be preserved
    // exactly; no create may collide with its identity anchor.
    let e = event(
        TZ,
        local(TZ, 2026, 1, 6, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=6"),
    );
    let now = utc(2026, 1, 1, 0, 0);
    let plan = plan_regeneration(&e, &[], &no_attendees(), now, window6()).unwrap();
    let mut instances = materialize(&e, &plan.creates);

    // Organizer moves the third night two hours later.
    let moved = &mut instances[2];
    moved.detached = true;
    moved.start += Duration::hours(2);
    moved.end += Duration::hours(2);
    moved.title_override = Some("Special edition".into());
    let moved_id = moved.id;
    let moved_anchor = moved.original_start;
    let moved_start = moved.start;

    let mut rescheduled = e.clone();
    rescheduled.recurrence.as_mut().unwrap().rrule = "FREQ=WEEKLY;BYDAY=WE;COUNT=6".into();

    let plan2 =
        plan_regeneration(&rescheduled, &instances, &no_attendees(), now, window6()).unwrap();

    assert_untouched(&plan2, moved_id);
    assert!(
        plan2
            .creates
            .iter()
            .all(|c| c.original_start != moved_anchor),
        "no create may duplicate the detached override's identity anchor"
    );
    // The untouched Tuesday nights are no longer produced: cancel-marked.
    let cancelled = plan2
        .updates
        .iter()
        .filter(|u| matches!(u, InstanceUpdate::MarkCancelled { .. }))
        .count();
    assert_eq!(
        cancelled, 5,
        "the five undetached Tuesday nights are cancel-marked"
    );
    assert_eq!(
        plan2.creates.len(),
        6,
        "six Wednesday nights are materialized"
    );
    assert!(plan2.prunes.is_empty());
    // And the moved night is still exactly where the organizer put it.
    assert_eq!(instances[2].start, moved_start);
}

#[test]
fn attendee_carrying_instance_is_treated_as_detached() {
    let e = event(
        TZ,
        local(TZ, 2026, 1, 6, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=4"),
    );
    let now = utc(2026, 1, 1, 0, 0);
    let plan = plan_regeneration(&e, &[], &no_attendees(), now, window6()).unwrap();
    let instances = materialize(&e, &plan.creates);

    let mut counts = HashMap::new();
    counts.insert(instances[1].id, 3u32);

    let mut rescheduled = e.clone();
    rescheduled.recurrence.as_mut().unwrap().rrule = "FREQ=WEEKLY;BYDAY=FR;COUNT=4".into();

    let plan2 = plan_regeneration(&rescheduled, &instances, &counts, now, window6()).unwrap();
    assert_untouched(&plan2, instances[1].id);
    assert!(
        plan2
            .creates
            .iter()
            .all(|c| c.original_start != instances[1].original_start),
        "no duplicate at the RSVP-carrying night's anchor"
    );
}

#[test]
fn time_shift_retargets_rows_keeping_their_identities() {
    // 19:00 → 20:00 on the same nights: every row realigns, nothing is
    // cancelled or created, identities (ids) persist.
    let e = event(
        TZ,
        local(TZ, 2026, 1, 6, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=6"),
    );
    let now = utc(2026, 1, 1, 0, 0);
    let plan = plan_regeneration(&e, &[], &no_attendees(), now, window6()).unwrap();
    let instances = materialize(&e, &plan.creates);

    let mut shifted = e.clone();
    shifted.dtstart += Duration::hours(1);
    shifted.dtend += Duration::hours(1);

    let plan2 = plan_regeneration(&shifted, &instances, &no_attendees(), now, window6()).unwrap();
    assert!(
        plan2.creates.is_empty(),
        "no new rows on a plain time shift"
    );
    assert!(plan2.prunes.is_empty());
    let aligns: Vec<_> = plan2
        .updates
        .iter()
        .filter_map(|u| match u {
            InstanceUpdate::Align { id, start, .. } => Some((*id, *start)),
            _ => None,
        })
        .collect();
    assert_eq!(aligns.len(), 6, "every night retargets in place");
    for (id, start) in aligns {
        let old = instances.iter().find(|i| i.id == id).unwrap();
        assert_eq!(start, old.start + Duration::hours(1));
    }
}

#[test]
fn duration_change_realigns_ends() {
    let e = event(
        TZ,
        local(TZ, 2026, 1, 6, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=4"),
    );
    let now = utc(2026, 1, 1, 0, 0);
    let plan = plan_regeneration(&e, &[], &no_attendees(), now, window6()).unwrap();
    let instances = materialize(&e, &plan.creates);

    let mut longer = e.clone();
    longer.dtend += Duration::hours(1); // now 3h

    let plan2 = plan_regeneration(&longer, &instances, &no_attendees(), now, window6()).unwrap();
    assert!(plan2.creates.is_empty());
    let aligned = plan2
        .updates
        .iter()
        .filter(|u| matches!(u, InstanceUpdate::Align { .. }))
        .count();
    assert_eq!(aligned, 4, "every night's end is realigned");
}

#[test]
fn exdate_added_later_cancel_marks_the_night_in_horizon() {
    let e = event(
        TZ,
        local(TZ, 2026, 1, 6, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=4"),
    );
    let now = utc(2026, 1, 1, 0, 0);
    let plan = plan_regeneration(&e, &[], &no_attendees(), now, window6()).unwrap();
    let instances = materialize(&e, &plan.creates);

    let mut with_ex = e.clone();
    with_ex
        .recurrence
        .as_mut()
        .unwrap()
        .exdates
        .push(instances[1].original_start);

    let plan2 = plan_regeneration(&with_ex, &instances, &no_attendees(), now, window6()).unwrap();
    assert_eq!(
        plan2.updates,
        vec![InstanceUpdate::MarkCancelled {
            id: instances[1].id
        }],
        "the excluded night is marked cancelled, not deleted"
    );
    assert!(plan2.creates.is_empty());
    assert!(plan2.prunes.is_empty());
}

#[test]
fn a_rule_change_back_revives_a_cancel_marked_night() {
    let e = event(
        TZ,
        local(TZ, 2026, 1, 6, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=4"),
    );
    let now = utc(2026, 1, 1, 0, 0);
    let plan = plan_regeneration(&e, &[], &no_attendees(), now, window6()).unwrap();
    let mut instances = materialize(&e, &plan.creates);

    // The night was rule-cancelled earlier (still undetached).
    instances[1].status = InstanceStatus::Cancelled;

    let plan2 = plan_regeneration(&e, &instances, &no_attendees(), now, window6()).unwrap();
    match plan2.updates.as_slice() {
        [InstanceUpdate::Align { id, start, .. }] => {
            assert_eq!(*id, instances[1].id);
            assert_eq!(*start, instances[1].original_start);
        }
        other => panic!("expected a single revival Align, got {other:?}"),
    }
}

#[test]
fn prune_only_beyond_horizon_attendee_free_undetached() {
    let e = event(
        TZ,
        local(TZ, 2026, 1, 6, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=30"),
    );
    let now = utc(2026, 1, 1, 0, 0);
    let wide = FeedWindow::new(12);
    let plan = plan_regeneration(&e, &[], &no_attendees(), now, wide).unwrap();
    let mut instances = materialize(&e, &plan.creates);
    assert_eq!(instances.len(), 30);

    // One far-future night is detached; one carries an RSVP.
    let last = instances.len() - 1;
    instances[last].detached = true;
    let mut counts = HashMap::new();
    counts.insert(instances[last - 1].id, 1u32);

    // Shrink to a 2-month window: nights beyond it are unproduced.
    let narrow = FeedWindow::new(2);
    let plan2 = plan_regeneration(&e, &instances, &counts, now, narrow).unwrap();

    let horizon = narrow.horizon(now);
    assert!(!plan2.prunes.is_empty());
    for id in &plan2.prunes {
        let row = instances.iter().find(|i| i.id == *id).unwrap();
        assert!(
            row.start > horizon,
            "pruned rows must lie beyond the horizon"
        );
        assert!(!row.detached);
        assert!(
            !counts.contains_key(id),
            "attendee-carrying rows are never pruned"
        );
    }
    assert_untouched(&plan2, instances[last].id);
    assert_untouched(&plan2, instances[last - 1].id);
    // In-horizon rows are never pruned.
    let in_horizon: Vec<_> = instances.iter().filter(|i| i.start <= horizon).collect();
    for row in in_horizon {
        assert!(!plan2.prunes.contains(&row.id));
    }
}

#[test]
fn create_batches_are_bounded() {
    let e = event(TZ, local(TZ, 2026, 1, 1, 19, 0), Some("FREQ=DAILY"));
    let now = utc(2026, 1, 1, 0, 0);
    let plan = plan_regeneration(&e, &[], &no_attendees(), now, window6()).unwrap();
    assert!(plan.creates.len() > 100);
    let batches: Vec<_> = plan.create_batches(50).collect();
    assert!(batches.iter().all(|b| b.len() <= 50));
    let total: usize = batches.iter().map(|b| b.len()).sum();
    assert_eq!(total, plan.creates.len());
    // A zero batch size is clamped, not a panic or an infinite loop.
    assert!(plan.create_batches(0).all(|b| b.len() == 1));
}
