// SPDX-License-Identifier: AGPL-3.0-only

use thiserror::Error;

#[derive(Debug, Error)]
pub enum RecurrenceError {
    /// The event's IANA timezone name did not parse.
    #[error("invalid IANA timezone: {0}")]
    InvalidTimezone(String),

    /// The RRULE string did not parse or failed validation against DTSTART.
    #[error("invalid recurrence rule: {0}")]
    InvalidRule(String),

    /// Expansion hit the safety cap before reaching the horizon — the rule
    /// is pathologically dense (e.g. `FREQ=SECONDLY`). Surfaced to the
    /// organizer rather than silently truncating, which would break the
    /// "materialized exactly to the horizon" invariant (DESIGN §5).
    #[error("recurrence expands to more than {cap} occurrences within the horizon")]
    TooManyOccurrences { cap: u16 },
}
