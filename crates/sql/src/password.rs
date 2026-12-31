//! Whether a script seems to hold a password, so that the history leaves it out
//! (docs/PROJECT.md 20.5). It prevents accidents; it does not find secrets.

use crate::scanner::Scanner;
use crate::token::{Dialect, TokenKind};

// @NOTE: the longest account is three tokens (`'u'@'h'`, `CURRENT_USER()`); a bound keeps
// the search linear.
const ACCOUNT_TOKEN_LIMIT: usize = 3;

// @NOTE: a `DO` block can hold one more quoted body (`EXECUTE $q$…$q$`); the bound keeps
// hostile nesting from being read once per level.
const BODY_DEPTH_LIMIT: usize = 2;

/// A token that carries meaning: no whitespace and no comments.
#[derive(Clone, Copy)]
struct Lexeme<'a> {
    kind: TokenKind,
    text: &'a str,
}

impl Lexeme<'_> {
    fn is_word(&self, word: &str) -> bool {
        self.kind == TokenKind::Word && self.text.eq_ignore_ascii_case(word)
    }

    fn is_string(&self) -> bool {
        matches!(self.kind, TokenKind::String | TokenKind::DollarString)
    }

    fn is_assignment(&self) -> bool {
        matches!(self.text, "=" | ":=" | "==")
    }

    /// A column or option name such as `password`, `SOURCE_PASSWORD` or `"Password"`.
    fn names_a_password(&self) -> bool {
        let name = match self.kind {
            TokenKind::Word => self.text,
            TokenKind::QuotedIdentifier => self.text.trim_matches(['"', '`', '[', ']']),
            _ => return false,
        };
        let suffix = b"password";
        let bytes = name.as_bytes();
        bytes.len() >= suffix.len()
            && bytes[bytes.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
    }
}

/// True when any statement of `script` seems to hold a password. Comments do not count.
pub fn may_hold_password(script: &str, dialect: Dialect) -> bool {
    holds_password(script, dialect, BODY_DEPTH_LIMIT)
}

fn holds_password(script: &str, dialect: Dialect, body_depth: usize) -> bool {
    let lexemes = lexemes(script, dialect);
    (0..lexemes.len()).any(|index| {
        let lexeme = lexemes[index];
        let rest = &lexemes[index + 1..];
        if lexeme.is_word("identified") {
            return true;
        }
        if lexeme.is_string() {
            let in_body = body_depth > 0
                && dollar_body(lexeme)
                    .is_some_and(|body| holds_password(body, dialect, body_depth - 1));
            return in_body || string_holds_password(lexeme.text);
        }
        if !lexeme.names_a_password() {
            return false;
        }
        let follows_set = index > 0 && lexemes[index - 1].is_word("set");
        is_followed_by_value(rest) || (follows_set && is_followed_by_account_value(rest))
    })
}

/// The script's lexemes, reading the body of a MySQL executable comment as the SQL it is.
fn lexemes(script: &str, dialect: Dialect) -> Vec<Lexeme<'_>> {
    let mut scanner = Scanner::new(script, dialect);
    let mut lexemes = Vec::new();
    let mut in_executable_comment = false;
    loop {
        // @NOTE: looked at before scanning: letting the scanner take the whole comment and
        // then going back into it would be quadratic on many unclosed openers.
        let position = scanner.position();
        let ahead = script.get(position..).unwrap_or("");
        if let Some(length) = executable_opener_length(ahead, dialect) {
            scanner.skip_to(position + length);
            in_executable_comment = true;
            continue;
        }
        if in_executable_comment && ahead.starts_with("*/") {
            scanner.skip_to(position + 2);
            in_executable_comment = false;
            continue;
        }
        let Some(token) = scanner.next() else {
            return lexemes;
        };
        if !token.kind.is_trivia() {
            lexemes.push(Lexeme {
                kind: token.kind,
                text: token.text(script),
            });
        }
    }
}

/// The length of a leading `/*!50700` or MariaDB `/*M!100100`, which only MySQL runs.
fn executable_opener_length(ahead: &str, dialect: Dialect) -> Option<usize> {
    if dialect != Dialect::MySql {
        return None;
    }
    let body = ahead
        .strip_prefix("/*!")
        .or_else(|| ahead.strip_prefix("/*M!"))?;
    let version_and_body = body.trim_start_matches(|c: char| c.is_ascii_digit());
    Some(ahead.len() - version_and_body.len())
}

/// Optionally `=` or `(`, then a string.
fn is_followed_by_value(rest: &[Lexeme]) -> bool {
    match rest {
        [first, value @ ..] if first.is_assignment() || first.text == "(" => starts_string(value),
        _ => starts_string(rest),
    }
}

/// `FOR account =`, then a string: the rest of MySQL's `SET PASSWORD FOR 'u'@'h' = '…'`.
fn is_followed_by_account_value(rest: &[Lexeme]) -> bool {
    let [first, account @ ..] = rest else {
        return false;
    };
    if !first.is_word("for") {
        return false;
    }
    let assignment = account
        .iter()
        .take(ACCOUNT_TOKEN_LIMIT + 1)
        .position(Lexeme::is_assignment);
    assignment.is_some_and(|index| starts_string(&account[index + 1..]))
}

/// A string literal, including one the scanner splits from its prefix: `N'…'`, `X'…'`,
/// `_utf8mb4'…'` or `U&'…'`.
fn starts_string(lexemes: &[Lexeme]) -> bool {
    match lexemes {
        [first, ..] if first.is_string() => true,
        [prefix, value, ..] if value.is_string() => {
            let is_letter = ["n", "x", "b"].iter().any(|letter| prefix.is_word(letter));
            is_letter || (prefix.kind == TokenKind::Word && prefix.text.starts_with('_'))
        }
        [prefix, ampersand, value, ..] => {
            prefix.is_word("u") && ampersand.text == "&" && value.is_string()
        }
        _ => false,
    }
}

/// The text between the tags of `$$…$$` or `$tag$…$tag$`, which is often SQL.
fn dollar_body(lexeme: Lexeme<'_>) -> Option<&str> {
    if lexeme.kind != TokenKind::DollarString {
        return None;
    }
    let (_, after_tag) = lexeme.text.strip_prefix('$')?.split_once('$')?;
    let body_end = after_tag
        .strip_suffix('$')
        .and_then(|text| text.rfind('$'))
        .unwrap_or(after_tag.len());
    after_tag.get(..body_end)
}

/// A connection string or URL that carries the password inside a literal.
fn string_holds_password(literal: &str) -> bool {
    let literal = literal.to_ascii_lowercase();
    assigns_key(&literal, "password") || assigns_key(&literal, "pwd") || holds_url_secret(&literal)
}

fn assigns_key(text: &str, key: &str) -> bool {
    text.match_indices(key)
        .any(|(start, _)| text[start + key.len()..].trim_start().starts_with('='))
}

/// `://name:secret@`, where the name may be empty (`redis://:secret@host`).
fn holds_url_secret(text: &str) -> bool {
    text.split("://").skip(1).any(|after_scheme| {
        // @NOTE: stopping at `/` keeps an `@` in a path out, and keeps the whole pass linear.
        let authority_end = after_scheme
            .find(|c: char| matches!(c, '/' | '?' | '#' | '\'' | '"') || c.is_whitespace())
            .unwrap_or(after_scheme.len());
        after_scheme[..authority_end]
            .rsplit_once('@')
            .and_then(|(user_info, _)| user_info.split_once(':'))
            .is_some_and(|(_, secret)| !secret.is_empty())
    })
}

#[cfg(test)]
#[path = "password_tests.rs"]
mod tests;
