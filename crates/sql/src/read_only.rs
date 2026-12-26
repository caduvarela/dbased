use crate::keyword::leading_word;
use crate::scanner::tokenize;
use crate::split::split_statements;
use crate::token::{Dialect, TokenKind};

const READING_STARTS: [&str; 8] = [
    "select", "with", "values", "table", "show", "describe", "desc", "explain",
];

// @NOTE: `update` also covers `FOR UPDATE`, which only costs reading such a result to its end.
const WRITING_WORDS: [&str; 19] = [
    "alter", "call", "copy", "create", "delete", "do", "drop", "execute", "grant", "insert",
    "into", "lock", "merge", "nextval", "refresh", "revoke", "setval", "truncate", "update",
];

/// Whether the text is one statement that is plainly a read, so stopping it half way loses
/// nothing. Anything unrecognised counts as a possible write.
///
/// @NOTE: this reads text, not the schema: a `SELECT` that calls a function with side effects
/// still passes. Never use it as a permission or safety boundary against writes.
pub fn is_clearly_read_only(source: &str, dialect: Dialect) -> bool {
    if split_statements(source, dialect).len() != 1 {
        return false;
    }
    let tokens = tokenize(source, dialect);
    // @NOTE: the server runs the body of an executable comment.
    if tokens
        .iter()
        .any(|token| token.kind == TokenKind::ExecutableComment)
    {
        return false;
    }
    let starts_reading =
        leading_word(source, &tokens).is_some_and(|word| is_one_of(word, &READING_STARTS));
    let writes = tokens
        .iter()
        .filter(|token| token.kind == TokenKind::Word)
        .any(|token| is_one_of(token.text(source), &WRITING_WORDS));
    starts_reading && !writes
}

fn is_one_of(word: &str, list: &[&str]) -> bool {
    list.iter().any(|known| word.eq_ignore_ascii_case(known))
}
