//! Statements that take no value: their run is refused before anything is sent
//! (docs/PROJECT.md 29.1 and 29.2).

use crate::params::{is_one_of, significant_tokens};
use crate::token::{Dialect, Token, TokenKind};

/// Why a statement with markers cannot be run with values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueRefusal {
    /// Its kind takes none: a `SET` or a role's password on Postgres, a view's definition.
    Statement,
    /// MySQL `ROW_COUNT()`, `FOUND_ROWS()` or a warning count: they would describe what
    /// DBased sends to set the values, not the statement before.
    ReadsStatementBefore,
}

/// `None` when nothing is known against it: the server then says what it thinks.
pub fn value_refusal(statement: &str, dialect: Dialect) -> Option<ValueRefusal> {
    let tokens = significant_tokens(statement, dialect);
    let words = Words {
        statement,
        tokens: &tokens,
    };
    if dialect == Dialect::MySql && words.read_the_statement_before() {
        return Some(ValueRefusal::ReadsStatementBefore);
    }
    let takes_none = words.defines_a_view()
        || (dialect == Dialect::Postgres && (words.is_a_setting() || words.sets_a_password()));
    takes_none.then_some(ValueRefusal::Statement)
}

/// `CREATE` of a function, procedure, trigger or event: its body is stored, not run.
pub(crate) fn stores_a_body(statement: &str, tokens: &[Token]) -> bool {
    let words = Words { statement, tokens };
    words.first_is(&["create"])
        && words
            .object()
            .is_some_and(|object| is_one_of(object, &["function", "procedure", "trigger", "event"]))
}

/// The kinds of object a `CREATE` or `ALTER` can name.
const OBJECTS: [&str; 27] = [
    "function",
    "procedure",
    "trigger",
    "event",
    "view",
    "table",
    "index",
    "schema",
    "database",
    "user",
    "role",
    "group",
    "type",
    "sequence",
    "extension",
    "domain",
    "policy",
    "rule",
    "server",
    "publication",
    "subscription",
    "language",
    "cast",
    "operator",
    "collation",
    "statistics",
    "tablespace",
];

struct Words<'a> {
    statement: &'a str,
    tokens: &'a [Token],
}

impl<'a> Words<'a> {
    fn text(&self, token: &Token) -> &'a str {
        token.text(self.statement)
    }

    fn first_is(&self, list: &[&str]) -> bool {
        let first = self.tokens.first();
        first.is_some_and(|token| is_one_of(self.text(token), list))
    }

    /// The first word that names a kind of object, past `OR REPLACE`, `DEFINER = …` and such.
    fn object(&self) -> Option<&'a str> {
        self.tokens
            .iter()
            .skip(1)
            .filter(|token| token.kind == TokenKind::Word)
            .map(|token| self.text(token))
            .find(|word| is_one_of(word, &OBJECTS))
    }

    fn has_word(&self, word: &str) -> bool {
        self.tokens.iter().any(|token| {
            token.kind == TokenKind::Word && self.text(token).eq_ignore_ascii_case(word)
        })
    }

    fn defines_a_view(&self) -> bool {
        self.first_is(&["create", "alter"])
            && self
                .object()
                .is_some_and(|object| object.eq_ignore_ascii_case("view"))
    }

    fn is_a_setting(&self) -> bool {
        self.first_is(&["set"])
    }

    fn sets_a_password(&self) -> bool {
        self.first_is(&["create", "alter"])
            && self
                .object()
                .is_some_and(|object| is_one_of(object, &["role", "user", "group"]))
            && self.has_word("password")
    }

    fn read_the_statement_before(&self) -> bool {
        let mut system_variable = false;
        self.tokens.iter().enumerate().any(|(index, token)| {
            let text = self.text(token);
            // @NOTE: `@@warning_count`, also as `@@session.warning_count`.
            system_variable =
                text == "@@" || (system_variable && token.kind != TokenKind::Operator);
            let counts_warnings =
                system_variable && is_one_of(text, &["warning_count", "error_count"]);
            let calls = is_one_of(text, &["row_count", "found_rows"])
                && self
                    .tokens
                    .get(index + 1)
                    .is_some_and(|next| self.text(next) == "(");
            counts_warnings || calls
        })
    }
}
