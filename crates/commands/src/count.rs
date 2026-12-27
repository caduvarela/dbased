//! Exact row counts, run only on request (docs/PROJECT.md 26.2). Plain data only.

use crate::{BrowseId, ConnectionId, LocalTime, Parameters, TabId};

/// What to count.
#[derive(Debug, Clone)]
pub enum CountTarget {
    /// The table of an open browse, as the database holds it: staged changes are not in it.
    Table { browse: BrowseId },
    /// The rows of one statement `dbased_sql::is_countable` accepts, run again on a session of
    /// its own.
    Statement {
        connection: ConnectionId,
        /// The tab the statement was run from, whose schema and settings the count takes.
        tab: Option<TabId>,
        sql: String,
        /// Those of the run that made the result being counted.
        parameters: Parameters,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountOutcome {
    Counted(RowCount),
    Cancelled,
}

/// A count of its own moment: rows may have changed since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowCount {
    pub rows: u64,
    pub counted_at: LocalTime,
}
