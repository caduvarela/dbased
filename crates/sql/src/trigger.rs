use crate::token::{Token, TokenKind};

/// Finds where a SQLite `CREATE TRIGGER` ends, with the state machine of `sqlite3_complete`:
/// only a `;` right after `; END` terminates it.
// @NOTE: counting `BEGIN`/`CASE` ... `END` would break on columns named `begin` or `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TriggerState {
    Start,
    Explain,
    Create,
    Body,
    BodySemicolon,
    BodyEnd,
    NotTrigger,
}

impl TriggerState {
    /// True while a `;` belongs to the trigger body instead of ending the statement.
    pub(crate) fn in_body(self) -> bool {
        matches!(self, TriggerState::Body | TriggerState::BodySemicolon)
    }

    /// The state after one non-trivia token of the current statement.
    pub(crate) fn advance(self, token: &Token, source: &str) -> Self {
        let text = token.text(source);
        let is_semicolon = token.kind == TokenKind::Punctuation && text == ";";
        let is_word =
            |keyword: &str| token.kind == TokenKind::Word && text.eq_ignore_ascii_case(keyword);
        match self {
            TriggerState::Start if is_word("EXPLAIN") => TriggerState::Explain,
            TriggerState::Start | TriggerState::Explain if is_word("CREATE") => {
                TriggerState::Create
            }
            // @NOTE: `QUERY PLAN` may sit between `EXPLAIN` and `CREATE`.
            TriggerState::Explain if is_word("QUERY") || is_word("PLAN") => TriggerState::Explain,
            TriggerState::Create if is_word("TEMP") || is_word("TEMPORARY") => TriggerState::Create,
            TriggerState::Create if is_word("TRIGGER") => TriggerState::Body,
            TriggerState::Body | TriggerState::BodySemicolon if is_semicolon => {
                TriggerState::BodySemicolon
            }
            TriggerState::BodySemicolon if is_word("END") => TriggerState::BodyEnd,
            TriggerState::Body | TriggerState::BodySemicolon | TriggerState::BodyEnd => {
                TriggerState::Body
            }
            TriggerState::Start
            | TriggerState::Explain
            | TriggerState::Create
            | TriggerState::NotTrigger => TriggerState::NotTrigger,
        }
    }
}
