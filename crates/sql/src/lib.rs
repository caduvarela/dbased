//! Pure SQL text handling for Postgres, MySQL and SQLite: a lossless tolerant scanner, statement
//! splitting, parameter marker detection, identifier quoting, formatting, read-only, transaction and schema change recognition, and what a half-typed statement asks to complete. No I/O, no async, no UI.

mod bind;
mod blank_line;
mod block;
mod completion;
mod countable;
mod formatter;
mod indentation;
mod keyword;
mod params;
mod password;
mod quote;
mod read_only;
mod reserved;
mod run_scope;
mod scanner;
mod schema_effect;
mod search_path;
mod session_trace;
mod source_table;
mod split;
mod token;
mod transaction_effect;
mod transaction_flow;
mod trigger;
mod valueless;
mod write_check;

pub use bind::{BindError, Bound, PositionMap, ValueSlot, bind, mixed_marker};
pub use completion::{
    CompletionContext, Cte, Name, Output, Place, Relation, Scope, Silence, Source,
    completion_context,
};
pub use countable::is_countable;
pub use formatter::{
    FormatError, FormatLayout, FormatStyle, KeywordCase, OffsetMap, Replacement, format_selection,
    format_selection_with, format_sql, format_sql_with, is_same_sql,
};
pub use indentation::{Indentation, MAX_INDENT, detect_indentation};
pub use keyword::first_keyword;
pub use params::{Marker, MarkerPlace, Parameter, find_parameters, named_markers, parameters_in};
pub use password::may_hold_password;
pub use quote::quote_if_needed;
pub use read_only::is_clearly_read_only;
pub use reserved::is_reserved;
pub use run_scope::{RunScope, statements_in};
pub use scanner::{Scanner, tokenize};
pub use schema_effect::{SchemaChangeTracker, SchemaEffect, schema_effect};
pub use search_path::{SearchPathChange, SearchPathTracker};
pub use session_trace::{SessionTrace, session_trace};
pub use source_table::{combines_result_sets, names_table_once};
pub use split::{Statement, split_statements, statement_at, statement_from};
pub use token::{Dialect, ParameterKind, Span, Token, TokenKind};
pub use transaction_effect::{TransactionEffect, transaction_effect};
pub use transaction_flow::{
    Boundary, Opens, Pending, commits_unasked, opens_transaction, saved_unasked,
    transaction_boundary, waits_to_be_saved,
};
pub use valueless::{ValueRefusal, value_refusal};
pub use write_check::needs_write_confirmation;

#[cfg(test)]
mod blank_line_tests;
#[cfg(test)]
mod completion_tests;
#[cfg(test)]
mod indentation_tests;
#[cfg(test)]
mod keyword_tests;
#[cfg(test)]
mod parameter_tests;
#[cfg(test)]
mod quote_tests;
#[cfg(test)]
mod read_only_tests;
#[cfg(test)]
mod schema_effect_tests;
#[cfg(test)]
mod search_path_tests;
#[cfg(test)]
mod session_trace_tests;
#[cfg(test)]
mod source_table_tests;
#[cfg(test)]
mod sqlite_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transaction_effect_tests;
#[cfg(test)]
mod transaction_flow_tests;
#[cfg(test)]
mod write_check_tests;
