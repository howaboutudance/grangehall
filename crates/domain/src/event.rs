// SPDX-License-Identifier: AGPL-3.0-only

//! The canonical event: a superset of an ActivityPub `Event` and an
//! iCalendar `VEVENT` (DESIGN §1). The recurrence rule on the series
//! parent is the single source of truth; occurrences are a regenerable
//! cache with stable identities (DESIGN §5).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{EventId, InstanceId, SourceId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventStatus {
    Scheduled,
    Cancelled,
}

impl EventStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scheduled => "scheduled",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "scheduled" => Some(Self::Scheduled),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceStatus {
    Scheduled,
    Cancelled,
}

impl InstanceStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scheduled => "scheduled",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "scheduled" => Some(Self::Scheduled),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }
}

/// Provenance: where the event came from (DESIGN §5 EVENT).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventOrigin {
    Local,
    Ingested,
}

impl EventOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Ingested => "ingested",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "local" => Some(Self::Local),
            "ingested" => Some(Self::Ingested),
            _ => None,
        }
    }
}

/// Ownership: locally owned vs. read-only mirror of an ingested source.
/// Adoption (PRD §6.3) moves `Mirror` → `Owned`; re-syncs never overwrite
/// owned events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventOwnership {
    Owned,
    Mirror,
}

impl EventOwnership {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owned => "owned",
            Self::Mirror => "mirror",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "owned" => Some(Self::Owned),
            "mirror" => Some(Self::Mirror),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Location {
    pub name: String,
    pub address: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

/// The recurrence rule and its exception/addition instants: the single
/// source of truth for a series' schedule (DESIGN §5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recurrence {
    /// RFC 5545 RRULE value, e.g. `FREQ=WEEKLY;BYDAY=TU`.
    pub rrule: String,
    pub exdates: Vec<DateTime<Utc>>,
    pub rdates: Vec<DateTime<Utc>>,
}

/// The canonical event (series parent). A non-recurring event is a series
/// of length one (DESIGN §5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: EventId,
    pub title: String,
    pub description: String,
    /// IANA time zone name; recurrence expands in this zone so wall times
    /// survive DST transitions.
    pub timezone: String,
    /// Start/end of the first occurrence (the series template times).
    pub dtstart: DateTime<Utc>,
    pub dtend: DateTime<Utc>,
    pub recurrence: Option<Recurrence>,
    pub status: EventStatus,
    pub location: Location,
    pub origin: EventOrigin,
    pub ownership: EventOwnership,
    pub calendar_source_id: Option<SourceId>,
    /// iCalendar identity for dedup across re-syncs (DESIGN §1).
    pub ical_uid: Option<String>,
    pub ical_sequence: Option<i32>,
    /// Lossless raw copy of the inbound representation, kept for provenance
    /// and round-tripping — never for querying (DESIGN §11).
    pub raw_ical: Option<String>,
    /// Per-event federation flag (DESIGN §7); dormant in Run 1.
    pub federate: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Event {
    /// Duration of one occurrence, applied to every expanded start.
    pub fn occurrence_duration(&self) -> chrono::Duration {
        self.dtend - self.dtstart
    }

    /// Whether a re-sync from the connected source may overwrite this
    /// event: only read-only mirrors are updatable by sync (PRD §6.3).
    pub fn sync_may_overwrite(&self) -> bool {
        self.origin == EventOrigin::Ingested && self.ownership == EventOwnership::Mirror
    }
}

/// A materialized occurrence: individually addressable, with a stable
/// identity that survives cache regeneration (DESIGN §5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventInstance {
    pub id: InstanceId,
    pub event_id: EventId,
    /// The instant this occurrence was scheduled for under the rule when
    /// first materialized: the identity anchor for regeneration matching.
    pub original_start: DateTime<Utc>,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub status: InstanceStatus,
    /// A detached override — individually moved, cancelled, or customized —
    /// always wins over series regeneration until explicitly reset
    /// (DESIGN §5 precedence rule).
    pub detached: bool,
    pub title_override: Option<String>,
    pub description_override: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl EventInstance {
    /// Effective title with any override applied.
    pub fn effective_title<'a>(&'a self, event: &'a Event) -> &'a str {
        self.title_override.as_deref().unwrap_or(&event.title)
    }

    /// Effective description with any override applied.
    pub fn effective_description<'a>(&'a self, event: &'a Event) -> &'a str {
        self.description_override
            .as_deref()
            .unwrap_or(&event.description)
    }

    /// Whether this occurrence has been individually customized relative to
    /// the rule-scheduled shape. Used when deciding to mark it detached.
    pub fn has_override(&self) -> bool {
        self.status == InstanceStatus::Cancelled
            || self.start != self.original_start
            || self.title_override.is_some()
            || self.description_override.is_some()
    }
}
