// SPDX-License-Identifier: AGPL-3.0-only

use thiserror::Error;

#[derive(Debug, Error)]
pub enum SourceError {
    #[error("fetch failed: {0}")]
    Fetch(#[from] reqwest::Error),

    #[error("feed returned HTTP {0}")]
    Status(u16),

    #[error("feed exceeds the {limit}-byte cap")]
    TooLarge { limit: usize },

    #[error("feed is not parseable iCalendar: {0}")]
    Parse(#[from] ical::IcalError),
}
