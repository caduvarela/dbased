//! Pure SQL text handling for Postgres, MySQL and SQLite: a lossless tolerant scanner, statement
//! splitting and parameter marker detection. No I/O, no async, no UI.

mod block;
mod params;
mod scanner;
mod split;
mod token;
mod trigger;

pub use params::{Parameter, find_parameters};
pub use scanner::{Scanner, tokenize};
pub use split::{Statement, split_statements, statement_at};
pub use token::{Dialect, ParameterKind, Span, Token, TokenKind};

#[cfg(test)]
mod sqlite_tests;
#[cfg(test)]
mod tests;
