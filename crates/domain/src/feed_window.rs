// SPDX-License-Identifier: AGPL-3.0-only

//! The one knob (DESIGN §5): the materialization horizon is *defined by*
//! the calendar feed's published window, never tuned independently. Every
//! consumer — the export feed, the expansion driver, the public pages —
//! derives its bound from this type, which eliminates the failure mode
//! where a far-future event is visible in the feed but has no materialized
//! occurrence to attend (or the reverse).

use chrono::{DateTime, Months, Utc};
use serde::{Deserialize, Serialize};

/// How far ahead the calendar feed commits to publishing events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedWindow {
    months: u32,
}

impl FeedWindow {
    /// Default published window: six months of upcoming events.
    pub const DEFAULT_MONTHS: u32 = 6;

    pub fn new(months: u32) -> Self {
        Self {
            months: months.max(1),
        }
    }

    pub fn months(self) -> u32 {
        self.months
    }

    /// The materialization horizon as of `now`: identical to the feed
    /// window by construction (DESIGN §5 — one parameter, not two).
    pub fn horizon(self, now: DateTime<Utc>) -> DateTime<Utc> {
        now.checked_add_months(Months::new(self.months))
            .unwrap_or(DateTime::<Utc>::MAX_UTC)
    }
}

impl Default for FeedWindow {
    fn default() -> Self {
        Self::new(Self::DEFAULT_MONTHS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizon_is_the_feed_window() {
        let now = DateTime::parse_from_rfc3339("2026-01-15T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let w = FeedWindow::new(6);
        assert_eq!(
            w.horizon(now),
            DateTime::parse_from_rfc3339("2026-07-15T12:00:00Z").unwrap()
        );
    }

    #[test]
    fn window_is_at_least_one_month() {
        assert_eq!(FeedWindow::new(0).months(), 1);
    }
}
