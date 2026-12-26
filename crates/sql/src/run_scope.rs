//! Which statements of a script one run sends. The UI, which asks about them, and the Core,
//! which checks and runs them, must choose the same ones (docs/PROJECT.md 16.5).

use crate::split::{split_statements, statement_at};
use crate::token::{Dialect, Span};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunScope {
    /// The statement at this byte offset.
    Current {
        cursor: usize,
    },
    /// The statements of this byte range, split on their own.
    Selection {
        start: usize,
        end: usize,
    },
    All,
}

/// The spans, in bytes of `script`, of the statements `scope` selects. `None` when a selection
/// is not a valid range of the script.
pub fn statements_in(script: &str, scope: RunScope, dialect: Dialect) -> Option<Vec<Span>> {
    let spans = match scope {
        RunScope::All => split_statements(script, dialect)
            .iter()
            .map(|statement| statement.span)
            .collect(),
        RunScope::Current { cursor } => {
            let statements = split_statements(script, dialect);
            statement_at(&statements, cursor)
                .map(|statement| statement.span)
                .into_iter()
                .collect()
        }
        RunScope::Selection { start, end } => split_statements(script.get(start..end)?, dialect)
            .iter()
            .map(|statement| Span {
                start: statement.span.start + start,
                end: statement.span.end + start,
            })
            .collect(),
    };
    Some(spans)
}
