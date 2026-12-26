//! The statement the cursor is writing, as far as completion reads it (docs/PROJECT.md 15.2).

use std::ops::Range;

use dbased_sql::{Dialect, Statement, split_statements, statement_at, statement_from};

/// Above this a script is not split whole on every edit.
pub const WHOLE_SPLIT_LIMIT: usize = 256 * 1024;

fn outer_end(statement: &Statement) -> usize {
    statement
        .terminator
        .map_or(statement.span.end, |terminator| terminator.end)
}

/// Whether the cursor is in `statement` or only whitespace past it, so that nothing else can be
/// the statement at the cursor.
fn reaches(statement: &Statement, script: &str, cursor: usize) -> bool {
    script
        .get(outer_end(statement)..cursor)
        .is_none_or(|gap| gap.trim().is_empty())
}

/// A blank line separates statements even without a terminator.
fn has_blank_line(text: &str) -> bool {
    let lines: Vec<&str> = text.split('\n').collect();
    let between = lines
        .get(1..lines.len().saturating_sub(1))
        .unwrap_or_default();
    between.iter().any(|line| line.trim().is_empty())
}

/// The bytes of `script` to complete in: the statement at `cursor`, or, after a terminator or
/// a blank line, what follows it up to the cursor. `known_start` is where the statement
/// started last time, for scripts too long to split whole; it is updated.
pub fn statement_around(
    script: &str,
    cursor: usize,
    dialect: Dialect,
    known_start: &mut Option<usize>,
) -> Range<usize> {
    let long = script.len() > WHOLE_SPLIT_LIMIT;
    // @NOTE: `DELIMITER` changes what ends a statement far below it.
    let reusable = long && !script.contains("DELIMITER") && !script.contains("delimiter");
    let found = known_start
        .filter(|start| reusable && *start <= cursor && script.is_char_boundary(*start))
        .and_then(|start| statement_from(script, start, cursor, dialect))
        .filter(|statement| reaches(statement, script, cursor));
    let range = match found {
        Some(statement) => around(script, cursor, &[statement]),
        None => around(script, cursor, &split_statements(script, dialect)),
    };
    *known_start = long.then_some(range.start);
    range
}

fn around(script: &str, cursor: usize, statements: &[Statement]) -> Range<usize> {
    let current = statement_at(statements, cursor).filter(|current| current.span.start <= cursor);
    let Some(current) = current else {
        return 0..cursor;
    };
    let terminated = current
        .terminator
        .is_some_and(|terminator| cursor >= terminator.end);
    let end = current.span.end;
    let past_blank = script.get(end..cursor).is_some_and(has_blank_line);
    if terminated || past_blank {
        // @NOTE: nothing significant is between, so this is where a comment would be.
        return outer_end(current).min(cursor)..cursor;
    }
    current.span.start..end.max(cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn around_mark(marked: &str) -> String {
        let cursor = marked.find('|').expect("a cursor mark");
        let script = marked.replacen('|', "", 1);
        let range = statement_around(&script, cursor, Dialect::Postgres, &mut None);
        script[range].to_string()
    }

    #[test]
    fn the_statement_at_the_cursor_is_the_one_completed() {
        assert_eq!(
            around_mark("select 1; select a| from t; x"),
            "select a from t"
        );
        assert_eq!(around_mark("select * from |"), "select * from ");
        assert_eq!(around_mark("select 1;| "), "");
        assert_eq!(around_mark("select 1;\nsel|"), "sel");
        // @NOTE: a half-typed first word is not yet known to start a statement.
        assert_eq!(around_mark("select 1\n\nsel|"), "select 1\n\nsel");
        assert_eq!(around_mark("select 1\n\nselect a|"), "select a");
        assert_eq!(around_mark("select 1;\n\n-- us|"), "\n\n-- us");
        assert_eq!(around_mark("select 1\n\n|"), "\n\n");
    }

    #[test]
    fn a_long_script_gives_the_same_statement_from_a_remembered_start() {
        let filler = "select 1;\n".repeat(WHOLE_SPLIT_LIMIT / 10 + 1);
        let script = format!("{filler}select a from t");
        let mut start = None;
        let first = statement_around(&script, script.len(), Dialect::Postgres, &mut start);
        assert_eq!(start, Some(filler.len()));
        let again = statement_around(&script, script.len(), Dialect::Postgres, &mut start);
        assert_eq!(first, again);
        assert_eq!(&script[first], "select a from t");
    }

    // @NOTE: typing a space must not make a long script be split whole again.
    #[test]
    fn whitespace_past_the_statement_gives_what_a_whole_split_gives() {
        let filler = "select 1;\n".repeat(WHOLE_SPLIT_LIMIT / 10 + 1);
        for typed in ["select ", "select a from t;\n", "select a from t\n\n  "] {
            let script = format!("{filler}{typed}");
            let mut remembered = Some(filler.len());
            let from_there =
                statement_around(&script, script.len(), Dialect::Postgres, &mut remembered);
            let from_the_top =
                statement_around(&script, script.len(), Dialect::Postgres, &mut None);
            assert_eq!(from_there, from_the_top, "after {typed:?}");
        }
    }
}
