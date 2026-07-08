// SPDX-License-Identifier: AGPL-3.0-only

//! RSVP: one attendee record per RSVP per occurrence, with the
//! pending→confirmed state machine (DESIGN §6.2) and magic-link
//! capabilities (DESIGN §5 MAGIC_LINK).
//!
//! PRIVACY (guardrail 4): the public attendance view is `PublicAttendee`
//! — alias and status only. It is constructed by conversion that cannot
//! carry contact fields; the contract-level twin lives in
//! `proto/events/v1/rsvp.proto`.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::{AttendeeId, InstanceId, MagicLinkId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RsvpStatus {
    Going,
    Maybe,
    NotGoing,
    Waitlisted,
}

impl RsvpStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Going => "going",
            Self::Maybe => "maybe",
            Self::NotGoing => "not_going",
            Self::Waitlisted => "waitlisted",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "going" => Some(Self::Going),
            "maybe" => Some(Self::Maybe),
            "not_going" => Some(Self::NotGoing),
            "waitlisted" => Some(Self::Waitlisted),
            _ => None,
        }
    }
}

/// Pending until the emailed confirmation link is followed. Pending RSVPs
/// never count toward the public headcount, hold no capacity, and are
/// purged after a bounded timeout (DESIGN §6.2, §6.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RsvpState {
    Pending,
    Confirmed,
}

impl RsvpState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Confirmed => "confirmed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pending" => Some(Self::Pending),
            "confirmed" => Some(Self::Confirmed),
            _ => None,
        }
    }
}

/// One RSVP to one occurrence. Display fields (alias, status) are public;
/// contact fields are organizer-only (DESIGN §5 ATTENDEE).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attendee {
    pub id: AttendeeId,
    pub instance_id: InstanceId,
    /// Public display alias; the only identity public viewers ever see.
    pub alias: String,
    /// Required contact channel (PRD §6.5); organizer-only.
    pub email: String,
    /// Optional; unverified until an SMS channel exists (PRD §7).
    pub phone: Option<String>,
    pub phone_verified: bool,
    pub status: RsvpStatus,
    pub state: RsvpState,
    pub email_notifications_opt_in: bool,
    pub sms_notifications_opt_in: bool,
    pub created_at: DateTime<Utc>,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

impl Attendee {
    /// Whether this RSVP appears on any public surface: confirmed only
    /// (DESIGN §6.2). Pending rows are structurally invisible.
    pub fn is_publicly_visible(&self) -> bool {
        self.state == RsvpState::Confirmed
    }

    /// Whether a pending RSVP is past its bounded confirmation window and
    /// due for purge (DESIGN §6.2).
    pub fn is_purge_due(&self, now: DateTime<Utc>, pending_ttl: Duration) -> bool {
        self.state == RsvpState::Pending && now - self.created_at > pending_ttl
    }

    /// The structurally-contactless public projection (guardrail 4).
    pub fn to_public(&self) -> PublicAttendee {
        PublicAttendee {
            alias: self.alias.clone(),
            status: self.status,
        }
    }
}

/// Alias and status only. No contact fields exist on this type, and none
/// may ever be added (IMPLEMENTATION_PLAN §7 guardrail 4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicAttendee {
    pub alias: String,
    pub status: RsvpStatus,
}

/// Aggregate public headcounts; confirmed RSVPs only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PublicAttendance {
    pub going: i32,
    pub maybe: i32,
    pub waitlisted: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MagicLinkPurpose {
    ConfirmEmail,
    EditRsvp,
}

impl MagicLinkPurpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ConfirmEmail => "confirm_email",
            Self::EditRsvp => "edit_rsvp",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "confirm_email" => Some(Self::ConfirmEmail),
            "edit_rsvp" => Some(Self::EditRsvp),
            _ => None,
        }
    }
}

/// A single-use token record; only the hash is ever at rest (DESIGN §5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MagicLink {
    pub id: MagicLinkId,
    pub attendee_id: AttendeeId,
    pub purpose: MagicLinkPurpose,
    /// SHA-256 of the token; the token itself exists only in the emailed
    /// link.
    pub token_hash: Vec<u8>,
    pub expires_at: DateTime<Utc>,
    pub used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl MagicLink {
    pub fn is_usable(&self, now: DateTime<Utc>) -> bool {
        self.used_at.is_none() && now < self.expires_at
    }
}
