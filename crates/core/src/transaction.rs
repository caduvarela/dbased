//! What DBased itself sends to open and end a transaction (docs/PROJECT.md Part 27). Static
//! text, never built from anything, and never shown as something the user ran.

use dbased_sql::Dialect;

use crate::{DatabaseErrorInfo, SessionHealth};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionControl {
    Begin,
    Commit,
    Rollback,
}

impl TransactionControl {
    // @NOTE: spelled out for MySQL, whose `completion_type` can make a bare `COMMIT` open the
    // next transaction or drop the connection.
    pub fn sql(self, dialect: Dialect) -> &'static str {
        match (self, dialect) {
            (Self::Begin, Dialect::MySql) => "START TRANSACTION",
            (Self::Begin, _) => "BEGIN",
            (Self::Commit, Dialect::MySql) => "COMMIT AND NO CHAIN NO RELEASE",
            (Self::Commit, _) => "COMMIT",
            (Self::Rollback, Dialect::MySql) => "ROLLBACK AND NO CHAIN NO RELEASE",
            (Self::Rollback, _) => "ROLLBACK",
        }
    }
}

/// What a `TransactionControl` left behind on a session that is still usable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlReport {
    /// As the server says it now: a refused commit may or may not have kept the transaction.
    pub session: SessionHealth,
    /// Set when the server refused.
    pub error: Option<DatabaseErrorInfo>,
}
