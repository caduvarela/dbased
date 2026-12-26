//! Whether a statement needs the user's agreement on a connection that confirms writes
//! (docs/PROJECT.md 16.3). Doubt counts as a write.

use crate::read_only::is_clearly_read_only;
use crate::scanner::tokenize;
use crate::token::{Dialect, TokenKind};

/// False only for a plain read and for plain transaction control.
///
/// @NOTE: it reads words, not the schema: a `SELECT` calling a function that writes passes.
/// It prevents accidents; it is not a permission.
pub fn needs_write_confirmation(statement: &str, dialect: Dialect) -> bool {
    if hides_code_in_a_comment(statement, dialect) {
        return true;
    }
    !is_clearly_read_only(statement, dialect) && !is_transaction_control(statement, dialect)
}

// @NOTE: MariaDB also runs the body of `/*M! ... */`, which the scanner reads as a comment.
fn hides_code_in_a_comment(statement: &str, dialect: Dialect) -> bool {
    dialect == Dialect::MySql
        && tokenize(statement, dialect).iter().any(|token| {
            token.kind == TokenKind::BlockComment && token.text(statement).starts_with("/*M!")
        })
}

/// Whether the whole statement is transaction control. It is safe to run unasked because every
/// write inside the transaction already asked.
fn is_transaction_control(statement: &str, dialect: Dialect) -> bool {
    let mut words = Vec::new();
    for token in tokenize(statement, dialect) {
        match token.kind {
            TokenKind::Whitespace | TokenKind::LineComment | TokenKind::BlockComment => {}
            TokenKind::Word => words.push(token.text(statement).to_ascii_lowercase()),
            TokenKind::Punctuation if token.text(statement) == "," => words.push(",".to_owned()),
            // @NOTE: only a savepoint can be quoted, and no rule reads its text.
            TokenKind::QuotedIdentifier => words.push("\"".to_owned()),
            _ => return false,
        }
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    matches_transaction_control(&words, dialect)
}

fn matches_transaction_control(words: &[&str], dialect: Dialect) -> bool {
    match words {
        ["begin", rest @ ..] => {
            let rest = match (dialect, rest) {
                (Dialect::Sqlite, ["deferred" | "immediate" | "exclusive", rest @ ..]) => rest,
                _ => rest,
            };
            are_transaction_modes(without_work(rest))
        }
        ["start", "transaction", rest @ ..] => are_transaction_modes(rest),
        ["rollback", rest @ ..] => match without_work(rest) {
            ["to", "savepoint", name] | ["to", name] => is_name(name),
            rest => ends_a_transaction(rest),
        },
        ["commit" | "end", rest @ ..] => ends_a_transaction(without_work(rest)),
        ["savepoint", name] | ["release", "savepoint", name] | ["release", name] => is_name(name),
        _ => false,
    }
}

fn without_work<'a, 'b>(words: &'a [&'b str]) -> &'a [&'b str] {
    match words {
        ["work" | "transaction", rest @ ..] => rest,
        _ => words,
    }
}

fn ends_a_transaction(words: &[&str]) -> bool {
    let words = match words {
        ["and", "chain", rest @ ..] | ["and", "no", "chain", rest @ ..] => rest,
        _ => words,
    };
    matches!(words, [] | ["release"] | ["no", "release"])
}

/// Nothing, or a list of the modes a transaction starts with, commas optional.
fn are_transaction_modes(mut words: &[&str]) -> bool {
    loop {
        words = match words {
            [] => return true,
            ["isolation", "level", "serializable", rest @ ..]
            | ["isolation", "level", "repeatable", "read", rest @ ..]
            | [
                "isolation",
                "level",
                "read",
                "committed" | "uncommitted",
                rest @ ..,
            ]
            | ["read", "only" | "write", rest @ ..]
            | ["not", "deferrable", rest @ ..]
            | ["deferrable", rest @ ..]
            | ["with", "consistent", "snapshot", rest @ ..] => rest,
            _ => return false,
        };
        if let [",", rest @ ..] = words {
            if rest.is_empty() {
                return false;
            }
            words = rest;
        }
    }
}

fn is_name(word: &str) -> bool {
    word != ","
}
