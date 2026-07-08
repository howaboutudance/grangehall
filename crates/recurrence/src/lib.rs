// SPDX-License-Identifier: AGPL-3.0-only

//! Recurrence expansion: rule → concrete occurrences.
//!
//! Owns EXDATE/RDATE handling, detached-override precedence (DESIGN §5),
//! DST correctness, and the bounded-batch expansion driver. Pure logic,
//! no I/O; the `rrule` crate is used only to expand RRULE strings.
//!
//! Implemented in seam B1 (IMPLEMENTATION_PLAN §4).
