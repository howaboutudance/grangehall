// SPDX-License-Identifier: AGPL-3.0-only

//! Calendar-source abstraction and the v1 iCal-subscription implementation
//! (DESIGN §4). A future two-way protocol (CalDAV) slots in as another
//! [`CalendarFeedSource`] implementation without touching call sites
//! (DESIGN §12).
//!
//! Three layers, none of which touch a database:
//!
//! - **Fetch** ([`IcalSubscriptionSource`]): conditional GET
//!   (If-None-Match / If-Modified-Since) against the subscription URL,
//!   returning [`FetchOutcome`] — either `NotModified` or parsed events
//!   plus fresh cache validators.
//! - **Sanitize** ([`sanitize_events`]): trust-scoped bounds (DESIGN §7)
//!   applied to everything that arrives from a connected feed — sizes
//!   capped, only modeled fields flow through, attachments never
//!   auto-forwarded.
//! - **Plan** ([`plan_sync`]): the pure mirror/adopt merge decision
//!   (PRD §6.3): creates for new UIDs, updates only for read-only mirrors
//!   with an advanced SEQUENCE, cancels for vanished mirrors — and adopted
//!   events are never overwritten, regardless of sequence. The resulting
//!   [`SyncPlan`] is data for the server/storage layer to apply.

mod error;
mod plan;
mod sanitize;
mod source;

pub use error::SourceError;
pub use plan::{
    FetchedSeries, MirrorUpdate, SkipReason, SkippedSync, SyncPlan, group_by_uid, plan_sync,
};
pub use sanitize::{
    MAX_DATE_LIST, MAX_DESCRIPTION_CHARS, MAX_EVENTS_PER_FEED, MAX_LOCATION_CHARS,
    MAX_RAW_VEVENT_BYTES, MAX_RRULE_CHARS, MAX_TITLE_CHARS, MAX_UID_CHARS, RejectedEvent,
    SanitizedFeed, sanitize_events,
};
pub use source::{CalendarFeedSource, FetchOutcome, IcalSubscriptionSource, MAX_FEED_BYTES};
