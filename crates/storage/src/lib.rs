// SPDX-License-Identifier: AGPL-3.0-only

//! Persistence: sqlx repositories, schema migrations, and the session store.
//!
//! Owner of the database schema (`migrations/`). Also home to the RSVP
//! pending→confirmed state machine, magic-link issue/verify, and
//! argon2id credential handling (seam B3, IMPLEMENTATION_PLAN §4).
//!
//! Every repository method takes a live `&mut PgConnection`, so calls
//! compose into caller-owned transactions — the substrate for the
//! enqueue-in-transaction guarantee (DESIGN §8).

pub mod auth;
pub mod consent;
pub mod error;
pub mod events;
pub mod instances;
pub mod links;
pub mod rsvp;
pub mod sources;
pub mod store_attachments;

pub use auth::{AdminCredentialRepo, SessionRepo};
pub use consent::ConsentRepo;
pub use error::{Result, StorageError};
pub use events::{EventRepo, EventUpdate, MirrorUpdate, NewEvent, NewMirrorEvent};
pub use instances::{InstanceOverride, InstanceRepo, NewInstanceRow};
pub use links::{LinkRepo, LinkUpdate, NewLink};
pub use rsvp::{AttendeeRepo, MagicLinkRepo, NewAttendee, SelfUpdate};
pub use sources::{CalendarSourceRepo, SyncBookkeeping};
pub use store_attachments::{AttachmentRepo, NewAttachment};

/// The Run 1 schema migrations. The server runs these at startup.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Hashes a capability token (session or magic-link) for at-rest storage.
/// SHA-256 suffices: the tokens are 256-bit random values, not passwords,
/// so no salt or work factor is needed — preimage resistance is what
/// keeps a leaked hash from becoming a usable token.
pub(crate) fn token_hash(token: &str) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    Sha256::digest(token.as_bytes()).to_vec()
}

/// Generates a fresh 256-bit URL-safe capability token.
pub(crate) fn generate_token() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}
