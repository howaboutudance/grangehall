// SPDX-License-Identifier: AGPL-3.0-only

//! The six Connect/gRPC-Web services (proto/events/v1). Auth is enforced
//! per-RPC at this boundary (DESIGN §6.2/§6.3): every private RPC calls
//! `authn::require_session` before touching storage; the public RPCs
//! never return contact-bearing types.

pub mod attachments_svc;
pub mod auth_svc;
pub mod events_svc;
pub mod links_svc;
pub mod rsvp_svc;
pub mod sources_svc;
