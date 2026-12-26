//! What the popup is told to show.

use std::ops::Range;

use dbased_commands::TableName;
use dbased_sql::Silence;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Table,
    View,
    Cte,
    Schema,
    Column,
    Alias,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestionRow {
    pub kind: RowKind,
    pub label: String,
    /// The bytes of `label` that the typed text matched.
    pub matched: Vec<Range<usize>>,
    /// The column's type and relation, or the table's schema.
    pub detail: String,
    /// What replaces the word.
    pub insert: String,
}

/// The popup's last line: why names are missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    NamesLoading { connection: String },
    NamesFailed { connection: String, message: String },
    Outdated { message: String },
    Truncated { connection: String, limit: usize },
    ColumnsLoading { table: String },
    ColumnsFailed { table: String, message: String },
    TableNotFound { table: String },
    UnknownQualifier { qualifier: String },
    NotConnected,
    NoTable,
    Inside(Silence),
    NoMatch { typed: String },
}

impl Status {
    pub fn text(&self) -> String {
        match self {
            Self::NamesLoading { connection } => {
                tr!("suggest.names_loading", connection = connection)
            }
            Self::NamesFailed {
                connection,
                message,
            } => tr!(
                "suggest.names_failed",
                connection = connection,
                message = message
            ),
            Self::Outdated { message } => tr!("suggest.outdated", message = message),
            Self::Truncated { connection, limit } => {
                let limit = crate::state::format_count(*limit as u64);
                tr!("suggest.truncated", connection = connection, limit = limit)
            }
            Self::ColumnsLoading { table } => tr!("suggest.columns_loading", table = table),
            Self::ColumnsFailed { table, message } => {
                tr!("suggest.columns_failed", table = table, message = message)
            }
            Self::TableNotFound { table } => tr!("suggest.table_not_found", table = table),
            Self::UnknownQualifier { qualifier } => {
                tr!("suggest.unknown_qualifier", qualifier = qualifier)
            }
            Self::NotConnected => tr!("suggest.not_connected"),
            Self::NoTable => tr!("suggest.no_table"),
            Self::Inside(silence) => match silence {
                Silence::String => tr!("suggest.inside_string"),
                Silence::Comment => tr!("suggest.inside_comment"),
                Silence::Number => tr!("suggest.inside_number"),
                Silence::Parameter => tr!("suggest.inside_parameter"),
            },
            Self::NoMatch { typed } => tr!("suggest.no_match", typed = typed),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Suggestions {
    /// What accepting replaces, in bytes of the script.
    pub word: Range<usize>,
    pub rows: Vec<SuggestionRow>,
    /// The row `Enter` takes without the user having moved to it.
    pub highlighted: Option<usize>,
    pub status: Option<Status>,
    /// Whether this is reason enough to open a popup the user did not ask for.
    pub opens: bool,
    /// The tables of the statement whose columns are to be had.
    pub wanted: Vec<TableName>,
    /// The system schema whose tables the cursor asks for.
    pub wanted_system_schema: Option<String>,
    /// Where the statement starts, in bytes of the script.
    pub statement: usize,
}
