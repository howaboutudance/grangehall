// SPDX-License-Identifier: AGPL-3.0-only

use thiserror::Error;

#[derive(Debug, Error)]
pub enum IcalError {
    /// The document is not parseable as a VCALENDAR at all. Individual
    /// malformed VEVENTs inside an otherwise valid calendar are *skipped*
    /// (reported via [`crate::ParsedFeed::skipped`]), not errors.
    #[error("invalid iCalendar document: {0}")]
    InvalidDocument(String),
}
