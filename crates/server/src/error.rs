// SPDX-License-Identifier: AGPL-3.0-only

//! Error → `tonic::Status` mapping at the service boundary. Internal
//! detail (SQL, row corruption) is logged, never surfaced to callers.

use tonic::Status;

pub fn storage_status(err: storage::StorageError) -> Status {
    use storage::StorageError as E;
    match err {
        E::NotFound => Status::not_found("not found"),
        E::InvalidState(msg) => Status::failed_precondition(msg),
        E::Corrupt(msg) => {
            tracing::error!(error = %msg, "corrupt row");
            Status::internal("internal error")
        }
        E::Hash => {
            tracing::error!("password hashing failure");
            Status::internal("internal error")
        }
        E::Sqlx(e) => {
            tracing::error!(error = %e, "database error");
            Status::internal("internal error")
        }
    }
}

pub fn sqlx_status(err: sqlx::Error) -> Status {
    tracing::error!(error = %err, "database error");
    Status::internal("internal error")
}

pub fn recurrence_status(err: recurrence::RecurrenceError) -> Status {
    Status::invalid_argument(format!("invalid recurrence: {err}"))
}

/// Parses a UUID id field or rejects the request.
pub fn parse_id<T: From<uuid::Uuid>>(field: &str, value: &str) -> Result<T, Status> {
    uuid::Uuid::parse_str(value)
        .map(T::from)
        .map_err(|_| Status::invalid_argument(format!("{field} is not a valid id")))
}
