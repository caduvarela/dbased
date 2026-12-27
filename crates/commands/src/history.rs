//! The query history: what was run before, to find it again (docs/PROJECT.md Part 20).

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::{SavedConnection, SavedParameter, StorageProblem};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HistoryId(pub i64);

/// In the computer's time zone; the UI writes it in the user's language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

#[derive(Clone, PartialEq, Eq)]
pub enum HistoryOutcome {
    Completed,
    /// `statement` is 1-based.
    Failed {
        statement: u32,
        message: String,
    },
    Cancelled {
        statement: u32,
    },
}

// @NOTE: an error message can quote the SQL, so only its length is printed.
impl fmt::Debug for HistoryOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Completed => formatter.write_str("Completed"),
            Self::Failed { statement, message } => formatter
                .debug_struct("Failed")
                .field("statement", statement)
                .field("message_length", &message.len())
                .finish(),
            Self::Cancelled { statement } => formatter
                .debug_struct("Cancelled")
                .field("statement", statement)
                .finish(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryRows {
    Returned(u64),
    Affected(u64),
}

/// One run, or the last of several of the same text. `Debug` prints only the length of the
/// SQL and of the message.
#[derive(Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: HistoryId,
    pub sql: Arc<str>,
    /// When the run started.
    pub ran_at: LocalTime,
    pub run_count: u32,
    pub connection: SavedConnection,
    pub database: Option<String>,
    pub statements: u32,
    pub elapsed: Duration,
    /// Only for a run of one statement.
    pub rows: Option<HistoryRows>,
    pub outcome: HistoryOutcome,
    /// The values of the last run; empty for a run as written.
    pub parameters: Vec<SavedParameter>,
}

impl fmt::Debug for HistoryEntry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HistoryEntry")
            .field("id", &self.id)
            .field("sql_length", &self.sql.len())
            .field("ran_at", &self.ran_at)
            .field("run_count", &self.run_count)
            .field("connection", &self.connection)
            .field("database", &self.database)
            .field("statements", &self.statements)
            .field("elapsed", &self.elapsed)
            .field("rows", &self.rows)
            .field("outcome", &self.outcome)
            .field("parameters", &self.parameters)
            .finish()
    }
}

/// Where a page ended: the next one starts after it, whatever was added meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryCursor {
    /// Milliseconds since 1970, UTC.
    pub ran_at_ms: i64,
    pub id: HistoryId,
}

/// `Debug` hides `text`: people search for pieces of their SQL.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct HistoryQuery {
    pub text: String,
    pub connection: Option<SavedConnection>,
    /// `None`: the first page.
    pub after: Option<HistoryCursor>,
}

impl fmt::Debug for HistoryQuery {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HistoryQuery")
            .field("text_length", &self.text.len())
            .field("connection", &self.connection)
            .field("after", &self.after)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPage {
    /// Newest first.
    pub entries: Vec<HistoryEntry>,
    /// `None`: the last page.
    pub next: Option<HistoryCursor>,
    /// First page only: every connection with entries, the latest used first.
    pub connections: Vec<SavedConnection>,
    pub now: LocalTime,
    pub notice: Option<HistoryNotice>,
}

/// Something that happened to the history which only its dialog says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryNotice {
    /// The last runs were not saved; cleared by a write that works.
    NotSaved(HistoryProblem),
    /// The file was damaged: it was kept under this name and a new one started.
    Replaced { broken: PathBuf },
}

/// Why the history cannot be read or written; the UI says it in the user's language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HistoryProblem {
    Storage(StorageProblem),
    /// Another copy of DBased, or another program, holds the file.
    Busy,
    /// A newer DBased wrote the file, so it is left untouched.
    NewerVersion,
    Damaged,
}
