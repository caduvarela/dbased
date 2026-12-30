//! What a statement leaves in the session it ran on, once its transaction is over
//! (docs/PROJECT.md Part 31).

use crate::params::{is_one_of, significant_tokens};
use crate::reserved::is_reserved;
use crate::scanner::tokenize;
use crate::token::{Dialect, Token, TokenKind};

/// In order: a session keeps the highest of what its statements left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SessionTrace {
    /// The next statement means the same on a new session.
    #[default]
    Nothing,
    /// Only the last generated key can still be asked for.
    LastKey,
    /// A setting, a temporary table, a lock, a prepared statement, or something not recognised:
    /// the next statement may mean something else on a new session.
    Settings,
}

const PLAIN_STARTS: [&str; 10] = [
    "select", "with", "values", "table", "show", "describe", "desc", "explain", "update", "delete",
];

const TRANSACTION_STARTS: [&str; 6] = ["begin", "start", "commit", "rollback", "end", "abort"];

/// They change what is stored, never the session, unless the object is temporary.
const SCHEMA_STARTS: [&str; 10] = [
    "create", "alter", "drop", "truncate", "comment", "grant", "revoke", "analyze", "vacuum",
    "reindex",
];

const KEEPING_WORDS: [&str; 12] = [
    "temp",
    "temporary",
    "into",
    "set_config",
    "get_lock",
    "nextval",
    "setval",
    "last_insert_id",
    "prepare",
    "load",
    "call",
    "session",
];

/// Functions of the servers that leave nothing. Any other may set or lock something.
#[rustfmt::skip]
const HARMLESS_FUNCTIONS: [&str; 78] = [
    "abs", "age", "any_value", "array_agg", "array_length", "avg", "bit_and", "bit_or", "bool_and",
    "bool_or", "btrim", "ceil", "ceiling", "char_length", "coalesce", "concat", "concat_ws",
    "count", "curdate", "current_setting", "curtime", "database", "date", "date_add",
    "date_format", "date_part", "date_sub", "date_trunc", "datediff", "day", "exp", "extract",
    "floor", "format", "from_unixtime", "gen_random_uuid", "generate_series", "greatest",
    "group_concat", "hex", "hour", "ifnull", "initcap", "instr", "json_agg", "json_build_object",
    "json_extract", "jsonb_agg", "jsonb_build_object", "least", "length", "ln", "log", "lower",
    "lpad", "ltrim", "make_interval", "max", "md5", "min", "month", "now", "nullif", "octet_length",
    "position", "power", "regexp_replace", "round", "rpad", "rtrim", "string_agg", "substr",
    "substring", "sum", "to_char", "trim", "unnest", "upper",
];

const MORE_HARMLESS_FUNCTIONS: [&str; 14] = [
    "to_date",
    "to_timestamp",
    "to_number",
    "unix_timestamp",
    "uuid",
    "version",
    "year",
    "sqrt",
    "random",
    "rand",
    "trunc",
    "split_part",
    "string_to_array",
    "row_to_json",
];

/// Reads one statement, as produced by the splitter.
///
/// @NOTE: this reads text, not the schema, so what a view or a trigger does is not seen.
pub fn session_trace(statement: &str, dialect: Dialect) -> SessionTrace {
    let runs_a_comment = tokenize(statement, dialect)
        .iter()
        .any(|token| token.kind == TokenKind::ExecutableComment);
    let tokens = significant_tokens(statement, dialect);
    let first = tokens.first().map_or("", |token| token.text(statement));
    if runs_a_comment || assigns_a_variable(statement, &tokens) {
        return SessionTrace::Settings;
    }
    if is_one_of(first, &TRANSACTION_STARTS) {
        return SessionTrace::Nothing;
    }
    if names_what_keeps(statement, &tokens) {
        // @NOTE: `INSERT INTO` is the one use of the word that leaves only a key.
        let inserts = is_one_of(first, &["insert", "replace"]);
        return match inserts && keeps_only_into(statement, &tokens) {
            true => after_insert(statement, &tokens),
            false => SessionTrace::Settings,
        };
    }
    if is_one_of(first, &SCHEMA_STARTS) {
        return SessionTrace::Nothing;
    }
    let known = is_one_of(first, &PLAIN_STARTS) && !has_word(statement, &tokens, "insert");
    if known && !calls_unknown_function(statement, &tokens) {
        SessionTrace::Nothing
    } else {
        SessionTrace::Settings
    }
}

fn after_insert(statement: &str, tokens: &[Token]) -> SessionTrace {
    // @NOTE: the table's own name stands before the list of its columns, like a call.
    let values = tokens
        .iter()
        .position(|token| {
            is_one_of(
                token.text(statement),
                &["values", "select", "value", "table"],
            )
        })
        .unwrap_or(tokens.len());
    if calls_unknown_function(statement, &tokens[values..]) {
        SessionTrace::Settings
    } else {
        SessionTrace::LastKey
    }
}

fn assigns_a_variable(statement: &str, tokens: &[Token]) -> bool {
    tokens.iter().any(|token| {
        let text = token.text(statement);
        let quoted = matches!(
            token.kind,
            TokenKind::String | TokenKind::DollarString | TokenKind::QuotedIdentifier
        );
        !quoted && (text == ":=" || (text.starts_with('@') && !text.starts_with("@@")))
    })
}

fn words<'a>(statement: &'a str, tokens: &'a [Token]) -> impl Iterator<Item = &'a str> {
    tokens
        .iter()
        .filter(|token| token.kind == TokenKind::Word)
        .map(|token| token.text(statement))
}

fn has_word(statement: &str, tokens: &[Token], wanted: &str) -> bool {
    words(statement, tokens).any(|word| word.eq_ignore_ascii_case(wanted))
}

fn is_keeping(word: &str) -> bool {
    is_one_of(word, &KEEPING_WORDS) || word.to_ascii_lowercase().starts_with("pg_")
}

fn names_what_keeps(statement: &str, tokens: &[Token]) -> bool {
    // @NOTE: `pg_catalog` and the like are only names; `pg_advisory_lock` is a call.
    let named = words(statement, tokens).any(|word| is_one_of(word, &KEEPING_WORDS));
    named || calls(statement, tokens).any(is_keeping)
}

fn keeps_only_into(statement: &str, tokens: &[Token]) -> bool {
    let mut keeping = words(statement, tokens).filter(|word| is_one_of(word, &KEEPING_WORDS));
    keeping
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("into"))
        && keeping.next().is_none()
        && !calls(statement, tokens).any(is_keeping)
}

fn calls_unknown_function(statement: &str, tokens: &[Token]) -> bool {
    calls(statement, tokens).any(|name| {
        !is_reserved(name)
            && !is_one_of(name, &HARMLESS_FUNCTIONS)
            && !is_one_of(name, &MORE_HARMLESS_FUNCTIONS)
    })
}

/// Every name followed by an opening parenthesis.
fn calls<'a>(statement: &'a str, tokens: &'a [Token]) -> impl Iterator<Item = &'a str> {
    tokens
        .windows(2)
        .filter(|pair| {
            matches!(pair[0].kind, TokenKind::Word | TokenKind::QuotedIdentifier)
                && pair[1].text(statement) == "("
        })
        .map(|pair| pair[0].text(statement))
}
