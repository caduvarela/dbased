//! Transaction modes (docs/PROJECT.md Part 27). DBased never commits or rolls back by itself.

use std::time::SystemTime;

/// When DBased opens a transaction before a statement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TransactionMode {
    /// Never; a `BEGIN` the user types still works.
    #[default]
    Off,
    /// Before the first statement that is not clearly read-only.
    Smart,
    /// Before the first statement of any kind.
    Manual,
}

/// The open transaction of a tab, whoever opened it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransactionInfo {
    pub opened_at: SystemTime,
    /// The statements waiting to be saved: the ones that may write, or all in `Manual`.
    pub statements: u32,
    /// Postgres only: nothing but a rollback works.
    pub aborted: bool,
}

/// How the user ends a transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionEnd {
    Commit,
    Rollback,
}
