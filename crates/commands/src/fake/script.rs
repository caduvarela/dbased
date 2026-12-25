use dbased_sql::{Dialect, Statement, split_statements, statement_at};

use crate::{DatabaseKind, ExecuteTarget};

/// What a statement's text asks the fake to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Select { rows: u64 },
    Fail { position: u32 },
    Sleep,
    Other,
}

pub fn parse_cue(statement: &str) -> Cue {
    let mut words = statement.split_whitespace();
    let first = words.next().unwrap_or("");
    if first.eq_ignore_ascii_case("select") {
        let rows = words.next().and_then(|word| word.parse::<u64>().ok());
        return rows.map_or(Cue::Other, |rows| Cue::Select { rows });
    }
    if first.eq_ignore_ascii_case("fail") {
        return Cue::Fail {
            position: fail_position(statement),
        };
    }
    if first.eq_ignore_ascii_case("sleep") {
        return Cue::Sleep;
    }
    Cue::Other
}

/// 1-based character offset of the word after `fail`, or 1 when there is none.
fn fail_position(statement: &str) -> u32 {
    let after_keyword = statement.trim_start().get(4..).unwrap_or("").trim_start();
    if after_keyword.is_empty() {
        return 1;
    }
    let prefix_chars = statement.chars().count() - after_keyword.chars().count();
    (prefix_chars + 1) as u32
}

/// A statement of the script: byte range into the whole script, plus its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptStatement {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

pub(super) fn dialect_of(kind: DatabaseKind) -> Dialect {
    match kind {
        DatabaseKind::Postgres => Dialect::Postgres,
        DatabaseKind::MySql => Dialect::MySql,
        DatabaseKind::Sqlite => Dialect::Sqlite,
    }
}

fn resolved(script: &str, statement: &Statement, offset: usize) -> ScriptStatement {
    ScriptStatement {
        start: statement.span.start + offset,
        end: statement.span.end + offset,
        text: statement.text(script).to_string(),
    }
}

/// The statements `target` selects; empty means nothing to run.
pub fn resolve_statements(
    script: &str,
    target: ExecuteTarget,
    kind: DatabaseKind,
) -> Vec<ScriptStatement> {
    let dialect = dialect_of(kind);
    match target {
        ExecuteTarget::All => split_statements(script, dialect)
            .iter()
            .map(|statement| resolved(script, statement, 0))
            .collect(),
        ExecuteTarget::Selection { start, end } => {
            let Some(selected) = script.get(start..end) else {
                return Vec::new();
            };
            split_statements(selected, dialect)
                .iter()
                .map(|statement| resolved(selected, statement, start))
                .collect()
        }
        ExecuteTarget::Current { cursor } => {
            let statements = split_statements(script, dialect);
            statement_at(&statements, cursor)
                .map(|statement| resolved(script, statement, 0))
                .into_iter()
                .collect()
        }
    }
}
