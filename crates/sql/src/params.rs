use crate::scanner::Scanner;
use crate::token::{Dialect, ParameterKind, Span, Token, TokenKind};
use crate::valueless::stores_a_body;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parameter {
    pub kind: ParameterKind,
    /// Covers the whole marker, prefix included: `?`, `$1`, `?1`, `:name`, `@name`.
    pub span: Span,
}

impl Parameter {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        self.span.text(source)
    }

    /// The name without its one-character prefix; `None` for the other kinds.
    // @NOTE: SQLite treats `:a`, `@a` and `$a` as distinct parameters; use `text` to tell them apart.
    pub fn name<'a>(&self, source: &'a str) -> Option<&'a str> {
        match self.kind {
            ParameterKind::Named => self.text(source).get(1..),
            _ => None,
        }
    }
}

/// Lists parameter markers in source order, ignoring strings, comments, dollar quotes,
/// `::` casts and `:name` inside `[...]`. A caller decides what to do with each kind:
/// `?` is a jsonb operator on Postgres, so anonymous markers are opt-in there (9.3).
pub fn find_parameters(source: &str, dialect: Dialect) -> Vec<Parameter> {
    Scanner::new(source, dialect)
        .filter_map(|token| match token.kind {
            TokenKind::Parameter(kind) => Some(Parameter {
                kind,
                span: token.span,
            }),
            _ => None,
        })
        .collect()
}

/// Where a `:name` stands, which changes what may be sent for it (docs/PROJECT.md 29.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerPlace {
    Value,
    /// Alone in `IN (:ids)`: takes several values.
    List,
    /// After `LIMIT` or `OFFSET`.
    Limit,
    /// Where a table or column is named, which a value cannot be.
    Name,
    /// The whole left side of `IS NULL` or `IS NOT NULL`.
    NullTest,
}

/// A marker that takes a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marker {
    /// Covers the prefix too, which is part of the name.
    pub span: Span,
    pub place: MarkerPlace,
}

impl Marker {
    pub fn name<'a>(&self, statement: &'a str) -> &'a str {
        self.span.text(statement)
    }
}

/// The markers of ONE statement, as the splitter cuts it, that DBased asks values for:
/// `:name`, and on SQLite also `@name` and `$name`. The body of a stored routine has none.
pub fn parameters_in(statement: &str, dialect: Dialect) -> Vec<Marker> {
    if !may_hold_a_name(statement, dialect) {
        return Vec::new();
    }
    let tokens = significant_tokens(statement, dialect);
    let is_named = |token: &Token| {
        token.kind == TokenKind::Parameter(ParameterKind::Named) && is_name(statement, token.span)
    };
    if !tokens.iter().any(is_named) || stores_a_body(statement, &tokens) {
        return Vec::new();
    }
    let around = Around {
        statement,
        tokens: &tokens,
    };
    tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| is_named(token))
        .map(|(index, token)| Marker {
            span: token.span,
            place: around.place_of(index),
        })
        .collect()
}

/// Every named marker of a whole script, those of stored bodies too: what an editor colors.
pub fn named_markers(script: &str, dialect: Dialect) -> Vec<Span> {
    if !may_hold_a_name(script, dialect) {
        return Vec::new();
    }
    find_parameters(script, dialect)
        .into_iter()
        .filter(|found| found.kind == ParameterKind::Named && is_name(script, found.span))
        .map(|found| found.span)
        .collect()
}

// @NOTE: keeps the usual statement, without any marker, from being scanned again.
fn may_hold_a_name(statement: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Sqlite => statement.contains([':', '@', '$']),
        Dialect::Postgres | Dialect::MySql => statement.contains(':'),
    }
}

/// Whether the token is a prefix followed by a name. SQLite's lexer also reads `$1`, `:1` and
/// the `:int` of `::int` as variables, which go to it as typed.
pub(crate) fn is_name(statement: &str, span: Span) -> bool {
    let first = span.text(statement).chars().nth(1);
    let after_a_colon = statement
        .get(..span.start)
        .is_some_and(|before| before.ends_with(':'));
    !after_a_colon && first.is_some_and(|first| first.is_alphabetic() || first == '_')
}

pub(crate) fn significant_tokens(statement: &str, dialect: Dialect) -> Vec<Token> {
    Scanner::new(statement, dialect)
        .filter(|token| !token.kind.is_trivia())
        .collect()
}

/// The significant tokens of a statement, to read what surrounds one of them.
struct Around<'a> {
    statement: &'a str,
    tokens: &'a [Token],
}

impl Around<'_> {
    fn text(&self, index: Option<usize>) -> &str {
        let token = index.and_then(|index| self.tokens.get(index));
        token.map_or("", |token| token.text(self.statement))
    }

    /// The token `back` places before `index`; empty before the start.
    fn before(&self, index: usize, back: usize) -> &str {
        self.text(index.checked_sub(back))
    }

    fn after(&self, index: usize, ahead: usize) -> &str {
        self.text(index.checked_add(ahead))
    }

    fn place_of(&self, index: usize) -> MarkerPlace {
        if self.is_alone_in_a_list(index) {
            MarkerPlace::List
        } else if self.is_tested_for_null(index) {
            MarkerPlace::NullTest
        } else if self.is_a_limit(index) {
            MarkerPlace::Limit
        } else if self.is_in_place_of_a_name(index) {
            MarkerPlace::Name
        } else {
            MarkerPlace::Value
        }
    }

    fn is_alone_in_a_list(&self, index: usize) -> bool {
        self.before(index, 1) == "("
            && self.before(index, 2).eq_ignore_ascii_case("in")
            && self.after(index, 1) == ")"
    }

    // @NOTE: in `a = :x is null` the test is of the comparison, not of the marker.
    fn is_tested_for_null(&self, index: usize) -> bool {
        let previous = self.before(index, 1);
        let starts_the_test = index == 0
            || is_one_of(
                previous,
                &[
                    "(", ",", "where", "and", "or", "not", "when", "case", "select", "then",
                    "else", "on", "having",
                ],
            );
        if !starts_the_test {
            return false;
        }
        let next = self.after(index, 1);
        if is_one_of(next, &["isnull", "notnull"]) {
            return true;
        }
        let second = self.after(index, 2);
        next.eq_ignore_ascii_case("is")
            && (second.eq_ignore_ascii_case("null")
                || (second.eq_ignore_ascii_case("not")
                    && self.after(index, 3).eq_ignore_ascii_case("null")))
    }

    fn is_a_limit(&self, index: usize) -> bool {
        let previous = self.before(index, 1);
        // @NOTE: MySQL and SQLite also write `LIMIT offset, count`.
        is_one_of(previous, &["limit", "offset"])
            || (previous == "," && self.before(index, 3).eq_ignore_ascii_case("limit"))
    }

    fn is_in_place_of_a_name(&self, index: usize) -> bool {
        let previous = self.before(index, 1);
        let further = self.before(index, 2);
        if previous.eq_ignore_ascii_case("by") {
            return is_one_of(further, &["order", "group"]);
        }
        if previous.eq_ignore_ascii_case("from") {
            return !further.eq_ignore_ascii_case("distinct");
        }
        is_one_of(previous, &["join", "into", "update"])
    }
}

pub(crate) fn is_one_of(word: &str, list: &[&str]) -> bool {
    list.iter().any(|known| word.eq_ignore_ascii_case(known))
}
