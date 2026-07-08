// SPDX-License-Identifier: AGPL-3.0-only

//! Recurrence expansion: rule → concrete occurrences (DESIGN §4, §5).
//!
//! The recurrence rule and its exception/addition dates on the series
//! parent are the single source of truth; materialized occurrences are a
//! regenerable cache with stable identities. This crate owns:
//!
//! - **Expansion** ([`expand`]): RRULE mechanics via the `rrule` crate,
//!   but EXDATE/RDATE semantics are ours, applied on UTC instants.
//!   Expansion happens in the event's timezone so wall times survive DST.
//! - **Reconciliation** ([`plan_regeneration`]): the two-pass DESIGN §5
//!   rule — detached overrides are preserved exactly and always win over
//!   series regeneration; the current rule is materialized around them;
//!   removed nights are cancel-marked, never silently dropped; pruning is
//!   limited to beyond-horizon, attendee-free, undetached rows.
//! - **Bounded batching** ([`RegenerationPlan::create_batches`]) so the
//!   writer never needs one large transaction.
//!
//! Pure logic: no I/O, no database, no async. The horizon is always
//! derived from [`domain::FeedWindow`] — one knob, never a second
//! parameter.

mod error;
mod expand;
mod plan;

pub use error::RecurrenceError;
pub use expand::{MAX_EXPANSION, Occurrence, expand};
pub use plan::{InstanceUpdate, NewOccurrence, RegenerationPlan, plan_regeneration};
