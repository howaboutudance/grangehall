// SPDX-License-Identifier: AGPL-3.0-only

//! Calendar-source abstraction and the v1 iCal-subscription implementation.
//!
//! Conditional-GET polling, mirror/adopt ownership semantics, and
//! sequence-based re-sync. A future CalDAV source slots in behind the
//! same trait (DESIGN §12).
//!
//! Implemented in seam B2 (IMPLEMENTATION_PLAN §4).
