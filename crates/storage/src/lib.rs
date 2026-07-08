// SPDX-License-Identifier: AGPL-3.0-only

//! Persistence: sqlx repositories, schema migrations, and the session store.
//!
//! Owner of the database schema (`migrations/`). Also home to the RSVP
//! pending→confirmed state machine, magic-link issue/verify, and
//! argon2id credential handling (seam B3, IMPLEMENTATION_PLAN §4).

/// The Run 1 schema migrations. The server runs these at startup.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");
