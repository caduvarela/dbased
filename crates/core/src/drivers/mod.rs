mod binding;
pub mod carrier;
mod certificate;
mod column_rows;
pub mod mysql;
mod object_names;
mod pool;
pub mod postgres;
mod session_support;
pub mod sqlite;

/// Whether a server error is one of the time limits of docs/PROJECT.md 26.1: Postgres
/// `statement_timeout` (57014) and `transaction_timeout` (25P04), MySQL `max_execution_time`.
pub(crate) fn is_time_limit(error: &crate::DatabaseErrorInfo) -> bool {
    matches!(error.sqlstate.as_str(), "57014" | "25P04")
        || error.detail.as_deref() == Some("MySQL error 3024")
}
