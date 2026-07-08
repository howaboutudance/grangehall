// SPDX-License-Identifier: AGPL-3.0-only

//! iCalendar translation: VEVENT ⇄ domain, feed emission (DESIGN §4).
//!
//! Round-trip *semantics* are owned here; the `icalendar` crate only
//! parses and serializes the wire format. Two directions:
//!
//! - **Parse** ([`parse_feed`]): an `.ics` body → [`ParsedEvent`]s that map
//!   onto `domain::Event` fields, retaining each VEVENT's raw text
//!   byte-losslessly for provenance (`raw_ical`, DESIGN §11 — round-tripped,
//!   never queried). Unknown or extension properties never break parsing.
//! - **Emit** ([`emit_feed`], [`emit_event`]): domain events + their
//!   materialized occurrences → a VCALENDAR. Series parents carry
//!   RRULE/EXDATE/RDATE; detached overrides emit as separate VEVENTs with
//!   RECURRENCE-ID; cancellations carry STATUS:CANCELLED; edits surface via
//!   SEQUENCE so subscribed apps update without re-subscription (PRD §6.2).
//!
//! ## Date conventions
//!
//! - **All-day events** (`VALUE=DATE`): start at 00:00 UTC on the start
//!   date; `DTEND` is exclusive per RFC 5545 (a missing `DTEND` means one
//!   day). The `all_day` flag is preserved on [`ParsedEvent`].
//! - **Floating times** (no `TZID`, no `Z`): interpreted as UTC.
//! - **Unknown TZIDs** (non-IANA, e.g. proprietary VTIMEZONE names): the
//!   wall time is interpreted as UTC; the raw VEVENT is retained losslessly
//!   so no information is destroyed.
//! - **DST gaps**: a local time that does not exist (spring-forward) is
//!   shifted forward one hour; an ambiguous time (fall-back) resolves to
//!   the earlier instant.

mod emit;
mod error;
mod parse;

pub use emit::{emit_event, emit_feed};
pub use error::IcalError;
pub use parse::{ParsedEvent, ParsedFeed, SkippedComponent, parse_feed};
