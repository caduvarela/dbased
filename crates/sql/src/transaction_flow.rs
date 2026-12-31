//! What running statements does to a tab's transaction: whether DBased opens one first, which
//! statements wait to be saved, and what would be saved without being asked
//! (docs/PROJECT.md Part 27). Shared by the Core and its fake.

use crate::scanner::tokenize;
use crate::token::{Dialect, TokenKind};
use crate::transaction_effect::{TransactionEffect, transaction_effect};

/// Which statements DBased opens a transaction for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opens {
    Never,
    /// Before a statement that may write.
    Writes,
    /// Before any statement that fits in a transaction.
    Anything,
}

/// What a statement the user typed does to the transaction when it succeeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boundary {
    Begins,
    Ends,
    /// Ends one and begins the next, as `COMMIT AND CHAIN` does.
    Chains,
}

pub fn opens_transaction(statement: &str, dialect: Dialect, opens: Opens) -> bool {
    // @NOTE: before the statement is read at all, so Off costs nothing.
    if opens == Opens::Never {
        return false;
    }
    let effect = transaction_effect(statement, dialect);
    match opens {
        Opens::Never => false,
        Opens::Writes => effect == TransactionEffect::MayWrite,
        Opens::Anything => matches!(
            effect,
            TransactionEffect::MayWrite | TransactionEffect::NothingToSave
        ),
    }
}

/// Whether a statement run inside a transaction is one of those waiting to be saved.
pub fn waits_to_be_saved(statement: &str, dialect: Dialect, opens: Opens) -> bool {
    match transaction_effect(statement, dialect) {
        TransactionEffect::ControlsTransaction => false,
        TransactionEffect::NothingToSave => opens == Opens::Anything,
        TransactionEffect::MayWrite
        | TransactionEffect::CommitsFirst
        | TransactionEffect::CannotRunInside => true,
    }
}

pub fn transaction_boundary(statement: &str, dialect: Dialect) -> Option<Boundary> {
    let words = leading_words(statement, dialect);
    let word = |index: usize| words.get(index).map_or("", String::as_str);
    let chains = words.windows(2).any(|pair| pair == ["and", "chain"]);
    match word(0) {
        "begin" if is_plain_begin(&words) => Some(Boundary::Begins),
        "start" if word(1) == "transaction" => Some(Boundary::Begins),
        "commit" | "rollback" | "end" | "abort" if words.iter().any(|known| known == "to") => None,
        "commit" | "rollback" if chains => Some(Boundary::Chains),
        "commit" | "rollback" => Some(Boundary::Ends),
        "end" | "abort" if dialect != Dialect::MySql => Some(Boundary::Ends),
        _ => None,
    }
}

/// Whether the statement saves what is waiting although nothing in it says so: only MySQL,
/// before DDL and the like, and when a `BEGIN` is typed inside a transaction.
pub fn commits_unasked(statement: &str, dialect: Dialect) -> bool {
    if dialect != Dialect::MySql {
        return false;
    }
    transaction_effect(statement, dialect) == TransactionEffect::CommitsFirst
        || transaction_boundary(statement, dialect) == Some(Boundary::Begins)
}

/// A tab's transaction before a script runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pending {
    pub open: bool,
    pub statements: u32,
}

/// The number of statements the script would save without the user saying so: those waiting
/// when the first statement that commits by itself is reached. `None` when nothing is at risk.
pub fn saved_unasked<'a>(
    statements: impl IntoIterator<Item = &'a str>,
    dialect: Dialect,
    opens: Opens,
    mut pending: Pending,
) -> Option<u32> {
    for statement in statements {
        if commits_unasked(statement, dialect) {
            if pending.statements > 0 {
                return Some(pending.statements);
            }
            pending = Pending::default();
        }
        match transaction_boundary(statement, dialect) {
            Some(Boundary::Begins) => pending.open = true,
            Some(Boundary::Ends) => pending = Pending::default(),
            Some(Boundary::Chains) => {
                pending = Pending {
                    open: true,
                    statements: 0,
                }
            }
            None => pending.open |= opens_transaction(statement, dialect, opens),
        }
        let effect = transaction_effect(statement, dialect);
        let waits = effect != TransactionEffect::CommitsFirst
            && waits_to_be_saved(statement, dialect, opens);
        if pending.open && waits {
            pending.statements = pending.statements.saturating_add(1);
        }
    }
    None
}

// @NOTE: anything else after `begin` is a MariaDB compound statement.
fn is_plain_begin(words: &[String]) -> bool {
    matches!(
        words.get(1).map(String::as_str),
        None | Some(";" | "work" | "transaction" | "deferred" | "immediate" | "exclusive")
            | Some("isolation" | "read" | "deferrable" | "not")
    )
}

fn leading_words(statement: &str, dialect: Dialect) -> Vec<String> {
    tokenize(statement, dialect)
        .iter()
        .filter(|token| !token.kind.is_trivia())
        .map(|token| match token.kind {
            TokenKind::Word => token.text(statement).to_ascii_lowercase(),
            _ => token.text(statement).to_owned(),
        })
        .take(6)
        .collect()
}
