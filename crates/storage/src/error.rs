// SPDX-License-Identifier: AGPL-3.0-only

/// Storage-layer errors. `NotFound` is a first-class variant so callers
/// can map it to their own not-found semantics without string matching.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("not found")]
    NotFound,
    /// The operation is not valid for the row's current state (e.g.
    /// adopting a local event, reordering links across owners).
    #[error("invalid state: {0}")]
    InvalidState(String),
    /// A row failed to map onto its domain type (unknown enum text, bad
    /// invariant). Indicates schema/code drift, not caller error.
    #[error("corrupt row: {0}")]
    Corrupt(String),
    #[error("password hashing failed")]
    Hash,
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
}

pub type Result<T> = std::result::Result<T, StorageError>;

/// Maps enum text from the database into a domain enum, treating unknown
/// values as row corruption (the schema CHECK should make this impossible).
pub(crate) fn parse_col<T>(parsed: Option<T>, table: &str, column: &str, value: &str) -> Result<T> {
    parsed.ok_or_else(|| StorageError::Corrupt(format!("{table}.{column} = {value:?}")))
}
