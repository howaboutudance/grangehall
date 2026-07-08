// SPDX-License-Identifier: AGPL-3.0-only

//! The canonical event model and core entities as pure types and rules
//! (DESIGN §4). No I/O; depends on nothing external beyond time/uuid/serde
//! primitives. The proto contract and the database schema both map onto
//! these types; conversion lives at the edges, never here.

mod attachment;
mod consent;
mod event;
mod feed_window;
mod ids;
mod link;
mod rsvp;
mod source;

pub use attachment::*;
pub use consent::*;
pub use event::*;
pub use feed_window::*;
pub use ids::*;
pub use link::*;
pub use rsvp::*;
pub use source::*;
