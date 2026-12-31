//! Where a fake tab looks unqualified names up. The real Core asks the session; the fake reads
//! the one form `set search_path to a, b` (docs/PROJECT.md 15.6).

use dbased_sql::{SearchPathChange, SearchPathTracker, first_keyword};

use super::catalog::default_schema;
use super::script::dialect_of;
use crate::{DatabaseKind, Event, TabId};

#[derive(Default)]
pub(super) struct TabSearchPath {
    tracker: SearchPathTracker,
    /// `None` while the tab is on the connection's default.
    schemas: Option<Vec<String>>,
    before_transaction: Option<Option<Vec<String>>>,
}

impl TabSearchPath {
    /// Follows one statement that ran and says whether the path may have changed.
    pub(super) fn observe(&mut self, kind: DatabaseKind, statement: &str) -> bool {
        let dialect = dialect_of(kind);
        match first_keyword(statement, dialect).as_str() {
            "begin" | "start" => self.before_transaction = Some(self.schemas.clone()),
            "commit" => self.before_transaction = None,
            "rollback" => {
                if let Some(schemas) = self.before_transaction.take() {
                    self.schemas = schemas;
                }
            }
            _ => {}
        }
        match self.tracker.observe(statement, dialect, true) {
            Some(SearchPathChange::Use(database)) => self.schemas = Some(vec![database]),
            Some(SearchPathChange::Reread) => {
                if let Some(schemas) = set_to(statement) {
                    self.schemas = schemas;
                }
            }
            None => return false,
        }
        true
    }

    /// Where a MySQL `USE` moved the tab, if it did.
    pub(super) fn database(&self) -> Option<&str> {
        self.schemas.as_ref()?.first().map(String::as_str)
    }

    pub(super) fn changed(&self, tab: TabId, kind: DatabaseKind) -> Event {
        let schemas = self
            .schemas
            .clone()
            .unwrap_or_else(|| vec![default_schema(kind).to_owned()]);
        Event::SearchPathChanged { tab, schemas }
    }

    pub(super) fn session_ended(&mut self) {
        *self = Self::default();
    }
}

/// The list of `set [session] search_path {to | =} ...`; the inner `None` is `default`.
fn set_to(statement: &str) -> Option<Option<Vec<String>>> {
    let text = statement.trim().trim_end_matches(';').replace('=', " = ");
    let mut words = text.split_whitespace();
    if !words.next()?.eq_ignore_ascii_case("set") {
        return None;
    }
    let mut word = words.next()?;
    if word.eq_ignore_ascii_case("session") {
        word = words.next()?;
    }
    let separator = words.next()?;
    let is_path = word.eq_ignore_ascii_case("search_path")
        && (separator == "=" || separator.eq_ignore_ascii_case("to"));
    if !is_path {
        return None;
    }
    let list = words.collect::<Vec<_>>().join(" ");
    if list.eq_ignore_ascii_case("default") {
        return Some(None);
    }
    let schemas = list
        .split(',')
        .map(|schema| schema.trim().trim_matches(['"', '\'']).to_owned())
        .filter(|schema| !schema.is_empty())
        .collect();
    Some(Some(schemas))
}
