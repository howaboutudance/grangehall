// SPDX-License-Identifier: AGPL-3.0-only

//! Federation: the group actor, outbox delivery, broadcast-only inbox,
//! and HTTP-Signature signing/verification (DESIGN §7).
//!
//! **Deliberately empty in Run 1** (IMPLEMENTATION_PLAN §1, guardrail 5).
//! The crate exists so the workspace shape is final; Run 2 adds code,
//! not structure. The follower/outbox tables likewise exist in the
//! schema but are never written to in Run 1.
