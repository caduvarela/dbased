//! What autocomplete offers at the cursor (docs/PROJECT.md 15.4, 15.5). Pure and synchronous,
//! so that the whole computation can be tested and timed without a window.

mod candidates;
mod columns;
mod relations;
mod rows;
mod statement;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod timing;

use dbased_commands::ErrorInfo;
use dbased_sql::{CompletionContext, Dialect, Place, completion_context, is_reserved};

use self::relations::{Binder, Problem};
use super::name_index::NameIndex;

pub use columns::{ColumnStore, SystemTable};
pub use rows::{RowKind, Status, SuggestionRow, Suggestions};

/// What the computation reads, all of it already in memory.
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    pub dialect: Dialect,
    /// The connection's name, for the status line.
    pub connection: &'a str,
    pub connected: bool,
    pub index: Option<&'a NameIndex>,
    pub names_loading: bool,
    pub names_error: Option<&'a ErrorInfo>,
    pub columns: &'a ColumnStore,
    pub search_path: &'a [String],
    /// `suggestions`: how many rows are offered.
    pub row_limit: usize,
    /// `indexed_objects`, to say how many names are known.
    pub object_limit: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Cursor<'a> {
    pub script: &'a str,
    pub offset: usize,
    /// The user asked for the list, so it may offer more and says why when it has nothing.
    pub asked: bool,
}

/// `statement_start` is remembered between calls, for scripts too long to split whole.
pub fn suggest(
    cursor: Cursor<'_>,
    statement_start: &mut Option<usize>,
    sources: &Sources<'_>,
) -> Suggestions {
    let around = statement::statement_around(
        cursor.script,
        cursor.offset,
        sources.dialect,
        statement_start,
    );
    let start = around.start;
    let statement = cursor.script.get(around).unwrap_or_default();
    let local = cursor.offset.saturating_sub(start);
    let context = completion_context(statement, local, sources.dialect);
    let mut found = in_statement(&context, local, cursor.asked, sources);
    found.word = context.word.start + start..context.word.end + start;
    found.statement = start;
    found
}

/// The suggestions for one statement, with `word` still relative to it.
fn in_statement(
    context: &CompletionContext,
    cursor: usize,
    asked: bool,
    sources: &Sources<'_>,
) -> Suggestions {
    let mut binder = Binder::new(context, sources);
    binder.want_named_tables();
    let mut found = Suggestions::default();
    if let Place::Never(silence) = context.place {
        if asked {
            found.status = Some(Status::Inside(silence));
            found.opens = true;
        }
        return binder.finish(found);
    }
    let qualified = !context.qualifier.is_empty();
    let listed_place = matches!(
        context.place,
        Place::Table | Place::Column | Place::TargetColumn
    );
    let has_word = !context.typed.is_empty() || qualified;
    if !asked && !(has_word && (listed_place || qualified)) {
        return binder.finish(found);
    }
    let offered = candidates::offer(&mut binder);
    found.highlighted = offered.highlighted;
    found.rows = offered.rows;
    found.status = status(context, sources, &binder, &found, asked);
    found.opens = asked || opens_by_itself(context, cursor, &found);
    binder.finish(found)
}

fn opens_by_itself(context: &CompletionContext, cursor: usize, found: &Suggestions) -> bool {
    // @NOTE: in the middle of a word the user is reading it, not writing it.
    if !context.quoted && context.word.end > cursor {
        return false;
    }
    let named_exactly = found
        .rows
        .iter()
        .any(|row| row.label.eq_ignore_ascii_case(&context.typed));
    if !context.quoted && is_reserved(&context.typed) && !named_exactly {
        return false;
    }
    if !found.rows.is_empty() {
        return true;
    }
    // @NOTE: a reason alone interrupts only where a name is certainly expected.
    let name_expected = context.place == Place::Table || !context.qualifier.is_empty();
    match &found.status {
        Some(Status::ColumnsLoading { .. }) => true,
        Some(_) => name_expected,
        None => false,
    }
}

/// The first reason names are missing (15.5).
fn status(
    context: &CompletionContext,
    sources: &Sources<'_>,
    binder: &Binder<'_>,
    found: &Suggestions,
    asked: bool,
) -> Option<Status> {
    let connection = || sources.connection.to_string();
    let message = |error: &ErrorInfo| crate::i18n::error_message(error);
    if !sources.connected {
        return Some(Status::NotConnected);
    }
    if sources.index.is_none() {
        if let Some(error) = sources.names_error {
            return Some(Status::NamesFailed {
                connection: connection(),
                message: message(error),
            });
        }
        if sources.names_loading {
            return Some(Status::NamesLoading {
                connection: connection(),
            });
        }
    }
    if let Some(error) = sources.names_error {
        return Some(Status::Outdated {
            message: message(error),
        });
    }
    if let Some(problem) = binder.problem() {
        return Some(match problem {
            Problem::Loading(table) => Status::ColumnsLoading {
                table: table.clone(),
            },
            Problem::Failed(table, error) => Status::ColumnsFailed {
                table: table.clone(),
                message: message(error),
            },
            Problem::NotFound(table) => Status::TableNotFound {
                table: table.clone(),
            },
            Problem::Unknown(qualifier) => Status::UnknownQualifier {
                qualifier: qualifier.clone(),
            },
        });
    }
    if !found.rows.is_empty() {
        return None;
    }
    if sources.index.is_some_and(|index| index.truncated) {
        return Some(Status::Truncated {
            connection: connection(),
            limit: sources.object_limit,
        });
    }
    if !asked {
        return None;
    }
    let no_table = context.place != Place::Table
        && context.qualifier.is_empty()
        && context
            .scopes
            .iter()
            .all(|scope| scope.relations.is_empty());
    if no_table && context.typed.is_empty() {
        return Some(Status::NoTable);
    }
    Some(Status::NoMatch {
        typed: context.typed.clone(),
    })
}
