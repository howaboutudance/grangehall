// SPDX-License-Identifier: AGPL-3.0-only

use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord,
            Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl From<Uuid> for $name {
            fn from(u: Uuid) -> Self {
                Self(u)
            }
        }

        impl From<$name> for Uuid {
            fn from(id: $name) -> Uuid {
                id.0
            }
        }

        impl std::str::FromStr for $name {
            type Err = uuid::Error;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Ok(Self(Uuid::parse_str(s)?))
            }
        }
    };
}

id_type!(
    /// Identity of a canonical event (series parent).
    EventId
);
id_type!(
    /// Stable identity of a materialized occurrence; survives regeneration
    /// (DESIGN §5).
    InstanceId
);
id_type!(
    /// Identity of one RSVP to one occurrence.
    AttendeeId
);
id_type!(
    /// Identity of a labeled external link.
    LinkId
);
id_type!(
    /// Identity of a connected calendar source.
    SourceId
);
id_type!(
    /// Identity of an object-storage-backed attachment.
    AttachmentId
);
id_type!(
    /// Identity of a magic-link token record.
    MagicLinkId
);
