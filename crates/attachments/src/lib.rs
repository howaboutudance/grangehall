// SPDX-License-Identifier: AGPL-3.0-only

//! Object-storage integration for attachments, deduplicated by content hash.
//!
//! A small trait with an S3-compatible (R2) implementation and a local
//! filesystem implementation for dev/test (IMPLEMENTATION_PLAN §2).
