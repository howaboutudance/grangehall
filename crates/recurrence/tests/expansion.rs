// SPDX-License-Identifier: AGPL-3.0-only

//! Expansion unit tests: EXDATE/RDATE ownership, DST wall-time stability
//! (DESIGN §10 "the classic recurrence defect class"), horizon bounding.

mod common;

use chrono::{Duration, Timelike};
use chrono_tz::America::Los_Angeles;
use common::{event, local, utc};
use recurrence::{MAX_EXPANSION, RecurrenceError, expand};

#[test]
fn non_recurring_is_a_series_of_length_one() {
    let e = event(
        "America/Los_Angeles",
        local("America/Los_Angeles", 2026, 1, 6, 19, 0),
        None,
    );
    let occ = expand(&e, utc(2026, 7, 1, 0, 0)).unwrap();
    assert_eq!(occ.len(), 1);
    assert_eq!(occ[0].start, e.dtstart);
    assert_eq!(occ[0].end, e.dtstart + Duration::hours(2));
}

#[test]
fn non_recurring_beyond_horizon_expands_to_nothing() {
    let e = event(
        "America/Los_Angeles",
        local("America/Los_Angeles", 2026, 9, 1, 19, 0),
        None,
    );
    let occ = expand(&e, utc(2026, 7, 1, 0, 0)).unwrap();
    assert!(occ.is_empty());
}

#[test]
fn weekly_count_produces_exactly_count() {
    let e = event(
        "America/Los_Angeles",
        local("America/Los_Angeles", 2026, 1, 6, 19, 0), // a Tuesday
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=5"),
    );
    let occ = expand(&e, utc(2026, 7, 1, 0, 0)).unwrap();
    assert_eq!(occ.len(), 5);
    for o in &occ {
        let la = o.start.with_timezone(&Los_Angeles);
        assert_eq!(la.hour(), 19, "wall time must stay 19:00");
    }
}

#[test]
fn exdate_removes_and_rdate_adds() {
    let mut e = event(
        "America/Los_Angeles",
        local("America/Los_Angeles", 2026, 1, 6, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=4"),
    );
    let skip = local("America/Los_Angeles", 2026, 1, 13, 19, 0);
    let extra = local("America/Los_Angeles", 2026, 1, 16, 20, 0); // a Friday one-off
    {
        let rec = e.recurrence.as_mut().unwrap();
        rec.exdates.push(skip);
        rec.rdates.push(extra);
    }
    let occ = expand(&e, utc(2026, 7, 1, 0, 0)).unwrap();
    let starts: Vec<_> = occ.iter().map(|o| o.start).collect();
    assert!(!starts.contains(&skip), "EXDATE instant must be removed");
    assert!(starts.contains(&extra), "RDATE instant must be added");
    assert_eq!(starts.len(), 4); // 4 rule dates - 1 exdate + 1 rdate
    assert!(starts.windows(2).all(|w| w[0] < w[1]), "sorted, deduped");
}

#[test]
fn exdate_wins_over_rdate_on_the_same_instant() {
    let mut e = event(
        "America/Los_Angeles",
        local("America/Los_Angeles", 2026, 1, 6, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=2"),
    );
    let clash = local("America/Los_Angeles", 2026, 2, 3, 19, 0);
    {
        let rec = e.recurrence.as_mut().unwrap();
        rec.rdates.push(clash);
        rec.exdates.push(clash);
    }
    let occ = expand(&e, utc(2026, 7, 1, 0, 0)).unwrap();
    assert!(occ.iter().all(|o| o.start != clash));
}

#[test]
fn spring_forward_keeps_wall_time() {
    // Weekly Tuesday 19:00 in LA across 2026-03-08 (PST→PDT).
    let e = event(
        "America/Los_Angeles",
        local("America/Los_Angeles", 2026, 2, 24, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=TU;COUNT=4"),
    );
    let occ = expand(&e, utc(2026, 7, 1, 0, 0)).unwrap();
    assert_eq!(occ.len(), 4);
    let mut offsets = std::collections::HashSet::new();
    for o in &occ {
        let la = o.start.with_timezone(&Los_Angeles);
        assert_eq!(la.hour(), 19, "wall time stays 19:00 across DST");
        offsets.insert(la.offset().to_string());
    }
    assert_eq!(
        offsets.len(),
        2,
        "the UTC offset must change across the transition"
    );
}

#[test]
fn fall_back_keeps_wall_time() {
    // Weekly Sunday 19:00 in LA across 2026-11-01 (PDT→PST).
    let e = event(
        "America/Los_Angeles",
        local("America/Los_Angeles", 2026, 10, 18, 19, 0),
        Some("FREQ=WEEKLY;BYDAY=SU;COUNT=4"),
    );
    let occ = expand(&e, utc(2027, 3, 1, 0, 0)).unwrap();
    assert_eq!(occ.len(), 4);
    for o in &occ {
        assert_eq!(o.start.with_timezone(&Los_Angeles).hour(), 19);
    }
}

#[test]
fn daily_series_crossing_fall_back_yields_one_occurrence_per_day() {
    // 01:30 local is ambiguous on 2026-11-01 (occurs twice); the series
    // must still produce exactly one occurrence per calendar day.
    let e = event(
        "America/Los_Angeles",
        local("America/Los_Angeles", 2026, 10, 30, 1, 30),
        Some("FREQ=DAILY;COUNT=5"),
    );
    let occ = expand(&e, utc(2026, 12, 1, 0, 0)).unwrap();
    assert_eq!(occ.len(), 5);
    let days: std::collections::HashSet<_> = occ
        .iter()
        .map(|o| o.start.with_timezone(&Los_Angeles).date_naive())
        .collect();
    assert_eq!(
        days.len(),
        5,
        "one occurrence per day, no doubled ambiguous night"
    );
}

#[test]
fn daily_series_crossing_spring_forward_does_not_panic_or_duplicate() {
    // 02:30 local does not exist on 2026-03-08; behavior for that night is
    // the rrule crate's policy — ours is that expansion stays sound:
    // sorted, unique, no panic.
    let e = event(
        "America/Los_Angeles",
        local("America/Los_Angeles", 2026, 3, 5, 2, 30),
        Some("FREQ=DAILY;COUNT=6"),
    );
    let occ = expand(&e, utc(2026, 6, 1, 0, 0)).unwrap();
    let starts: Vec<_> = occ.iter().map(|o| o.start).collect();
    assert!(starts.windows(2).all(|w| w[0] < w[1]));
    assert!(
        occ.len() >= 5,
        "at most the nonexistent night may be skipped"
    );
}

#[test]
fn open_ended_daily_is_bounded_exactly_by_the_horizon() {
    let dtstart = local("America/Los_Angeles", 2026, 1, 1, 19, 0);
    let e = event("America/Los_Angeles", dtstart, Some("FREQ=DAILY"));
    let horizon = utc(2026, 3, 1, 12, 0);
    let occ = expand(&e, horizon).unwrap();
    assert!(!occ.is_empty());
    assert!(
        occ.iter().all(|o| o.start <= horizon),
        "nothing beyond the horizon"
    );
    // The day before the horizon must be present (expansion reaches it).
    let last = occ.last().unwrap().start;
    assert!(horizon - last < Duration::days(1) + Duration::hours(1));
}

#[test]
fn pathologically_dense_rule_is_an_error_not_a_truncation() {
    let e = event(
        "America/Los_Angeles",
        local("America/Los_Angeles", 2026, 1, 1, 0, 0),
        Some("FREQ=MINUTELY"),
    );
    let err = expand(&e, utc(2026, 7, 1, 0, 0)).unwrap_err();
    match err {
        RecurrenceError::TooManyOccurrences { cap } => assert_eq!(cap, MAX_EXPANSION),
        other => panic!("expected TooManyOccurrences, got {other}"),
    }
}

#[test]
fn invalid_timezone_and_rule_are_reported() {
    let mut e = event("Not/A_Zone", utc(2026, 1, 6, 3, 0), Some("FREQ=WEEKLY"));
    assert!(matches!(
        expand(&e, utc(2026, 7, 1, 0, 0)),
        Err(RecurrenceError::InvalidTimezone(_))
    ));
    e.timezone = "America/Los_Angeles".into();
    e.recurrence.as_mut().unwrap().rrule = "FREQ=NONSENSE".into();
    assert!(matches!(
        expand(&e, utc(2026, 7, 1, 0, 0)),
        Err(RecurrenceError::InvalidRule(_))
    ));
}
