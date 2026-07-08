// SPDX-License-Identifier: AGPL-3.0-only

//! The consent ledger: append-only, per-channel opt-in/opt-out records —
//! the legal basis for contacting an attendee (PRD §7, DESIGN §5).
//! Append-only is guardrail 7: no update path exists anywhere, including
//! at the database level.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::AttendeeId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsentChannel {
    Email,
    Sms,
    Webpush,
}

impl ConsentChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::Sms => "sms",
            Self::Webpush => "webpush",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "email" => Some(Self::Email),
            "sms" => Some(Self::Sms),
            "webpush" => Some(Self::Webpush),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsentAction {
    OptIn,
    OptOut,
}

impl ConsentAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OptIn => "opt_in",
            Self::OptOut => "opt_out",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "opt_in" => Some(Self::OptIn),
            "opt_out" => Some(Self::OptOut),
            _ => None,
        }
    }
}

/// One append-only ledger entry. Carries the contact value itself so the
/// compliance record survives any attendee lifecycle event (ADR-002).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsentRecord {
    /// Ledger sequence number (assigned by the store).
    pub id: i64,
    pub attendee_id: AttendeeId,
    pub channel: ConsentChannel,
    pub action: ConsentAction,
    /// The email address or phone number the consent applies to, captured
    /// at the moment of consent.
    pub contact_value: String,
    /// Where the consent was given, e.g. `rsvp_form`, `self_edit`.
    pub source: String,
    pub occurred_at: DateTime<Utc>,
}
