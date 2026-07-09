// SPDX-License-Identifier: AGPL-3.0-only

//! Composition root: hosts the private API (gRPC-Web via tonic-web), the
//! public HTTP surface (pages, iCalendar feeds), the static frontend, and
//! the embedded workers (DESIGN §2, §8). Assembled in seam B4.

pub mod app;
pub mod authn;
pub mod config;
pub mod convert;
pub mod error;
pub mod grpc;
pub mod jobs;
pub mod public;
pub mod ratelimit;
pub mod regen;
pub mod state;
pub mod sync;

/// Generated private-API contract (proto/events/v1, see ADR-001).
pub mod proto {
    pub mod events {
        pub mod v1 {
            #![allow(clippy::all)]
            tonic::include_proto!("events.v1");
        }
    }
}
