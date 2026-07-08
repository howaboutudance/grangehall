// SPDX-License-Identifier: AGPL-3.0-only

//! iCalendar translation: VEVENT ⇄ domain, feed emission.
//!
//! Round-trip semantics are owned here; the `icalendar` crate only
//! parses and serializes the wire format.
//!
//! Implemented in seam B2 (IMPLEMENTATION_PLAN §4).
