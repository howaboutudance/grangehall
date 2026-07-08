// SPDX-License-Identifier: AGPL-3.0-only

//! Labeled external links: ticketing, albums, streams (PRD §6.6). Owned by
//! exactly one of an event or an occurrence (DESIGN §5 TICKET_LINK).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{EventId, InstanceId, LinkId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Presale,
    Door,
    General,
    Album,
    Stream,
    Other,
}

impl LinkKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Presale => "presale",
            Self::Door => "door",
            Self::General => "general",
            Self::Album => "album",
            Self::Stream => "stream",
            Self::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "presale" => Some(Self::Presale),
            "door" => Some(Self::Door),
            "general" => Some(Self::General),
            "album" => Some(Self::Album),
            "stream" => Some(Self::Stream),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// Exactly one owner: never both, never neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkOwner {
    Event(EventId),
    Instance(InstanceId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketLink {
    pub id: LinkId,
    pub owner: LinkOwner,
    pub kind: LinkKind,
    pub label: String,
    pub url: String,
    /// Display order within the owner, ascending (PRD §6.6).
    pub position: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
