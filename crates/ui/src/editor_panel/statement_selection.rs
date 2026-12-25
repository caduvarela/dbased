//! Alt+Up and Alt+Down: select the statement above or below (docs/PROJECT.md 9.4).

use std::ops::Range;

use dbased_sql::{Dialect, Statement, split_statements, statement_at};
use gpui::{Context, Window};

use super::EditorPanel;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Previous,
    Next,
}

impl EditorPanel {
    pub fn select_statement(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialect) = self.state.read(cx).tab_dialect(self.tab) else {
            return;
        };
        self.editor.update(cx, |editor, cx| {
            let script = editor.value();
            let selection = editor.selected_range();
            let target = target_statement(&script, dialect, selection, editor.cursor(), step);
            if let Some(range) = target {
                editor.set_selected_range(range, cx);
                editor.focus(window, cx);
            }
        });
    }
}

/// Where a statement ends, its terminator included.
fn outer_end(statement: &Statement) -> usize {
    statement
        .terminator
        .map_or(statement.span.end, |terminator| terminator.end)
}

/// The text to select: the neighbour of the statement that is selected or holds the cursor,
/// else that statement itself. From between statements, the closest one in the direction.
fn target_statement(
    script: &str,
    dialect: Dialect,
    selection: Range<usize>,
    cursor: usize,
    step: Step,
) -> Option<Range<usize>> {
    let statements = split_statements(script, dialect);
    let selected = statements.iter().position(|statement| {
        statement.span.start == selection.start
            && (statement.span.end == selection.end || outer_end(statement) == selection.end)
    });
    let current = selected.or_else(|| {
        statements
            .iter()
            .position(|statement| (statement.span.start..=outer_end(statement)).contains(&cursor))
    });
    let neighbour = match (step, current) {
        (Step::Previous, Some(index)) => index.checked_sub(1),
        (Step::Next, Some(index)) => Some(index + 1),
        (Step::Previous, None) => statements
            .iter()
            .rposition(|statement| statement.span.start < cursor),
        (Step::Next, None) => statements
            .iter()
            .position(|statement| statement.span.start > cursor),
    };
    let target = neighbour
        .and_then(|index| statements.get(index))
        .or_else(|| current.and_then(|index| statements.get(index)))
        .or_else(|| statement_at(&statements, cursor))?;
    Some(target.span.start..target.span.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = "select 1;\nselect 2;\n\nselect 3";

    fn target(selection: Range<usize>, cursor: usize, step: Step) -> Option<&'static str> {
        target_statement(SCRIPT, Dialect::Postgres, selection, cursor, step)
            .map(|range| &SCRIPT[range])
    }

    fn from_cursor(cursor: usize, step: Step) -> Option<&'static str> {
        target(cursor..cursor, cursor, step)
    }

    #[test]
    fn inside_a_statement_the_neighbour_is_selected() {
        assert_eq!(from_cursor(12, Step::Previous), Some("select 1"));
        assert_eq!(from_cursor(12, Step::Next), Some("select 3"));
        assert_eq!(from_cursor(19, Step::Previous), Some("select 1"));
    }

    #[test]
    fn a_selected_statement_moves_on() {
        assert_eq!(target(10..18, 18, Step::Previous), Some("select 1"));
        assert_eq!(target(10..19, 19, Step::Next), Some("select 3"));
    }

    #[test]
    fn with_nothing_further_the_current_statement_is_selected() {
        assert_eq!(from_cursor(3, Step::Previous), Some("select 1"));
        assert_eq!(target(21..29, 29, Step::Next), Some("select 3"));
    }

    #[test]
    fn between_statements_the_closest_one_in_the_direction_is_selected() {
        assert_eq!(from_cursor(20, Step::Previous), Some("select 2"));
        assert_eq!(from_cursor(20, Step::Next), Some("select 3"));
    }

    #[test]
    fn a_script_without_statements_selects_nothing() {
        let found = target_statement("-- note", Dialect::Postgres, 0..0, 0, Step::Next);
        assert_eq!(found, None);
    }
}
