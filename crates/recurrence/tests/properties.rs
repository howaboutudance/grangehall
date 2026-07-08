// SPDX-License-Identifier: AGPL-3.0-only

//! Property tests (DESIGN §10): expansion stability across expand/re-expand,
//! horizon bounding, identity uniqueness, and detached-override survival
//! under arbitrary rules and windows.

mod common;

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use common::{event, local, materialize};
use domain::FeedWindow;
use proptest::prelude::*;
use recurrence::{InstanceUpdate, expand, plan_regeneration};

const TZ: &str = "America/Los_Angeles";

#[derive(Debug, Clone)]
struct Series {
    dtstart: DateTime<Utc>,
    rrule: String,
    window: FeedWindow,
    now: DateTime<Utc>,
}

fn series_strategy() -> impl Strategy<Value = Series> {
    let freq = prop_oneof![
        Just("DAILY".to_string()),
        Just("WEEKLY".to_string()),
        Just("MONTHLY".to_string()),
    ];
    (
        freq,
        1u32..=3,                        // INTERVAL
        proptest::option::of(1u32..=40), // COUNT
        0i64..365,                       // dtstart offset days from 2026-01-01
        0u32..24,                        // dtstart hour
        1u32..=6,                        // feed window months
    )
        .prop_map(|(freq, interval, count, day_offset, hour, months)| {
            let mut rrule = format!("FREQ={freq};INTERVAL={interval}");
            if let Some(c) = count {
                rrule.push_str(&format!(";COUNT={c}"));
            }
            let base = local(TZ, 2026, 1, 1, 0, 0)
                + Duration::days(day_offset)
                + Duration::hours(i64::from(hour));
            Series {
                dtstart: base,
                rrule,
                window: FeedWindow::new(months),
                now: local(TZ, 2026, 1, 1, 0, 0),
            }
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Expansion is sorted, duplicate-free, horizon-bounded, and idempotent.
    #[test]
    fn expansion_is_sound_and_stable(s in series_strategy()) {
        let e = event(TZ, s.dtstart, Some(&s.rrule));
        let horizon = s.window.horizon(s.now);
        let occ = expand(&e, horizon).unwrap();

        let starts: Vec<_> = occ.iter().map(|o| o.start).collect();
        prop_assert!(starts.windows(2).all(|w| w[0] < w[1]), "sorted, unique");
        prop_assert!(starts.iter().all(|st| *st <= horizon), "never beyond horizon");
        prop_assert!(occ.iter().all(|o| o.end == o.start + Duration::hours(2)));

        let again = expand(&e, horizon).unwrap();
        prop_assert_eq!(occ, again, "expand/re-expand is idempotent");
    }

    /// Fresh materialization then re-plan is a no-op, and identity anchors
    /// are unique.
    #[test]
    fn regeneration_is_idempotent(s in series_strategy()) {
        let e = event(TZ, s.dtstart, Some(&s.rrule));
        let plan = plan_regeneration(&e, &[], &HashMap::new(), s.now, s.window).unwrap();

        let anchors: HashSet<_> = plan.creates.iter().map(|c| c.original_start).collect();
        prop_assert_eq!(anchors.len(), plan.creates.len(), "no duplicate identity anchors");

        let instances = materialize(&e, &plan.creates);
        let again = plan_regeneration(&e, &instances, &HashMap::new(), s.now, s.window).unwrap();
        prop_assert!(again.is_noop(), "re-plan of unchanged series: {:?}", again);
    }

    /// Under an arbitrary rule change, detached overrides are never touched
    /// and no create collides with their anchors; batches stay bounded.
    #[test]
    fn detached_overrides_always_survive(
        s in series_strategy(),
        new_rule in prop_oneof![
            Just("FREQ=WEEKLY;INTERVAL=1;COUNT=10".to_string()),
            Just("FREQ=DAILY;INTERVAL=2;COUNT=25".to_string()),
            Just("FREQ=WEEKLY;BYDAY=WE;COUNT=8".to_string()),
            Just("FREQ=MONTHLY;COUNT=5".to_string()),
        ],
        detach_mask in proptest::collection::vec(any::<bool>(), 64),
        batch in 1usize..50,
    ) {
        let e = event(TZ, s.dtstart, Some(&s.rrule));
        let plan = plan_regeneration(&e, &[], &HashMap::new(), s.now, s.window).unwrap();
        let mut instances = materialize(&e, &plan.creates);

        let mut detached_ids = HashSet::new();
        let mut detached_anchors = HashSet::new();
        for (i, inst) in instances.iter_mut().enumerate() {
            if *detach_mask.get(i % detach_mask.len()).unwrap_or(&false) {
                inst.detached = true;
                inst.start += Duration::hours(1);
                inst.end += Duration::hours(1);
                detached_ids.insert(inst.id);
                detached_anchors.insert(inst.original_start);
            }
        }

        let mut changed = e.clone();
        changed.recurrence.as_mut().unwrap().rrule = new_rule;
        let plan2 = plan_regeneration(&changed, &instances, &HashMap::new(), s.now, s.window)
            .unwrap();

        for u in &plan2.updates {
            let id = match u {
                InstanceUpdate::Align { id, .. } => id,
                InstanceUpdate::MarkCancelled { id } => id,
            };
            prop_assert!(!detached_ids.contains(id), "detached override updated");
        }
        for id in &plan2.prunes {
            prop_assert!(!detached_ids.contains(id), "detached override pruned");
        }
        for c in &plan2.creates {
            prop_assert!(
                !detached_anchors.contains(&c.original_start),
                "create collides with a detached anchor"
            );
        }
        prop_assert!(plan2.create_batches(batch).all(|b| b.len() <= batch));

        // Applying the plan leaves unique anchors across the whole set.
        let mut anchors: Vec<_> = instances
            .iter()
            .filter(|i| !plan2.prunes.contains(&i.id))
            .map(|i| {
                plan2.updates.iter().find_map(|u| match u {
                    InstanceUpdate::Align { id, original_start, .. } if *id == i.id => {
                        Some(*original_start)
                    }
                    _ => None,
                })
                .unwrap_or(i.original_start)
            })
            .collect();
        anchors.extend(plan2.creates.iter().map(|c| c.original_start));
        let unique: HashSet<_> = anchors.iter().copied().collect();
        prop_assert_eq!(unique.len(), anchors.len(), "anchors stay unique after applying");
    }
}
