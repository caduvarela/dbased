//! How one statement relates to a transaction DBased would open just before it
//! (docs/PROJECT.md Part 27).

mod mysql;
mod postgres;
mod sqlite;

use crate::read_only::is_clearly_read_only;
use crate::scanner::tokenize;
use crate::split::split_statements;
use crate::token::{Dialect, Token, TokenKind};

/// What opening a transaction just before a statement would mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransactionEffect {
    /// Nothing to save: a plain read, or a setting that Roll back is no use for.
    NothingToSave,
    /// Writes, or may write. Everything not recognised is here.
    MayWrite,
    /// Starts, ends or configures transactions itself, so it is sent as typed.
    ControlsTransaction,
    /// MySQL: commits what is open by itself before running.
    CommitsFirst,
    /// The server refuses or ignores it inside a transaction, or it saves no data and is only
    /// sometimes allowed there. It runs outside when nothing is open.
    CannotRunInside,
}

/// Classifies one statement, as produced by the splitter.
///
/// @NOTE: this reads text, not the schema: a `SELECT` calling a function that writes is
/// `NothingToSave`, and a `CALL` or `EXECUTE` hiding a commit is `MayWrite`.
pub fn transaction_effect(statement: &str, dialect: Dialect) -> TransactionEffect {
    let Some(comments) = ConditionalComments::find(statement, dialect) else {
        return effect_of_plain_text(statement, dialect);
    };
    let with_bodies = effect_of_plain_text(&comments.with_bodies, dialect);
    if significant_words(&comments.without_bodies, dialect).is_empty() {
        return with_bodies;
    }
    let without_bodies = effect_of_plain_text(&comments.without_bodies, dialect);
    if with_bodies == without_bodies {
        return with_bodies;
    }
    // @NOTE: not `CommitsFirst`, which would run a skipped comment's neighbour unprotected.
    TransactionEffect::MayWrite
}

/// The two readings of a text with MySQL `/*! */` or MariaDB `/*M! */` comments: the server
/// runs their bodies or skips them, depending on its version.
struct ConditionalComments {
    with_bodies: String,
    without_bodies: String,
}

impl ConditionalComments {
    fn find(statement: &str, dialect: Dialect) -> Option<Self> {
        if dialect != Dialect::MySql {
            return None;
        }
        let mut found = false;
        let mut with_bodies = String::with_capacity(statement.len());
        let mut without_bodies = String::with_capacity(statement.len());
        for token in tokenize(statement, dialect) {
            let text = token.text(statement);
            let Some(body) = conditional_body(&token, text) else {
                with_bodies.push_str(text);
                without_bodies.push_str(text);
                continue;
            };
            found = true;
            with_bodies.push(' ');
            with_bodies.push_str(body);
            with_bodies.push(' ');
            without_bodies.push(' ');
        }
        found.then_some(Self {
            with_bodies,
            without_bodies,
        })
    }
}

fn conditional_body<'a>(token: &Token, text: &'a str) -> Option<&'a str> {
    let opened = match token.kind {
        TokenKind::ExecutableComment => text.strip_prefix("/*!"),
        TokenKind::BlockComment => text.strip_prefix("/*M!"),
        _ => None,
    }?;
    let body = opened.strip_suffix("*/").unwrap_or(opened);
    Some(body.trim_start_matches(|character: char| character.is_ascii_digit()))
}

fn effect_of_plain_text(statement: &str, dialect: Dialect) -> TransactionEffect {
    let words = significant_words(statement, dialect);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let known = match dialect {
        Dialect::Postgres => postgres::known_effect(&words),
        Dialect::MySql => mysql::known_effect(&words),
        Dialect::Sqlite => sqlite::known_effect(&words),
    };
    let effect = known.unwrap_or_else(|| {
        if is_clearly_read_only(statement, dialect) {
            TransactionEffect::NothingToSave
        } else {
            TransactionEffect::MayWrite
        }
    });
    // @NOTE: a text sent whole may hide a write after a harmless first statement.
    let hides_more = effect == TransactionEffect::NothingToSave
        && split_statements(statement, dialect).len() > 1;
    if hides_more {
        return TransactionEffect::MayWrite;
    }
    effect
}

/// One entry per token that carries meaning, lowercased, starting at the one that may name the
/// statement. Quoted names keep their quotes and strings become `'`, so neither reads as a word.
fn significant_words(statement: &str, dialect: Dialect) -> Vec<String> {
    tokenize(statement, dialect)
        .iter()
        .filter(|token| !token.kind.is_trivia())
        .map(|token| match token.kind {
            TokenKind::String | TokenKind::DollarString => "'".to_owned(),
            _ => token.text(statement).to_ascii_lowercase(),
        })
        .skip_while(|word| word == "(" || word == ";")
        .collect()
}

fn unquoted(word: &str) -> &str {
    word.trim_matches(|character| matches!(character, '"' | '`' | '\'' | '[' | ']'))
}
