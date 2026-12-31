//! Enter after a finished statement starts the new line at column 0, whatever the line above
//! is indented by (docs/PROJECT.md 9.2).

use dbased_sql::{Dialect, split_statements, tokenize};
use gpui::{Context, Div, Focusable as _, InteractiveElement as _, Window};
use gpui_component::input::Enter;

use super::EditorPanel;

impl EditorPanel {
    /// Takes Enter of `element`'s editor before the input sees it.
    pub(super) fn capture_new_line(element: Div, cx: &mut Context<Self>) -> Div {
        element.capture_action(cx.listener(|panel, action: &Enter, window, cx| {
            if !action.secondary {
                panel.end_statement_line(window, cx);
            }
        }))
    }

    // @NOTE: several cursors are left to the input, which indents each like the line above.
    fn end_statement_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialect) = self.state.read(cx).tab_dialect(self.tab) else {
            return;
        };
        let editor = self.editor.read(cx);
        // @NOTE: the search box of the editor sends the same action.
        let in_the_text = editor.focus_handle(cx).is_focused(window);
        if !in_the_text || !editor.is_editable() || self.has_several_cursors(cx) {
            return;
        }
        let menu_is_open =
            editor.completion_menu_state().open || editor.code_action_menu_state().open;
        if menu_is_open || !editor.selected_range().is_empty() {
            return;
        }
        if !follows_finished_statement(&editor.value(), editor.cursor(), dialect) {
            return;
        }
        cx.stop_propagation();
        self.quiet_edit = true;
        self.close_suggestions(cx);
        self.editor
            .update(cx, |editor, cx| editor.replace("\n", window, cx));
    }
}

/// Whether only blanks and comments lie between a statement's terminator and `cursor`, with
/// the terminator on the cursor's line or that line still blank.
fn follows_finished_statement(text: &str, cursor: usize, dialect: Dialect) -> bool {
    let Some(before) = text.get(..cursor) else {
        return false;
    };
    let statements = split_statements(before, dialect);
    let Some(terminator) = statements.last().and_then(|last| last.terminator) else {
        return false;
    };
    let after = &before[terminator.end..];
    let is_nothing = tokenize(after, dialect)
        .iter()
        .all(|token| token.kind.is_trivia() || token.span.text(after) == ";");
    let line = &before[before.rfind('\n').map_or(0, |newline| newline + 1)..];
    is_nothing && (line.trim().is_empty() || !after.contains('\n'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn follows(marked: &str, dialect: Dialect) -> bool {
        let cursor = marked.find('|').unwrap();
        follows_finished_statement(&marked.replace('|', ""), cursor, dialect)
    }

    #[test]
    fn a_line_after_a_terminator_starts_over() {
        for text in [
            "select * \n  from app.logs \n where user_id is not null;|",
            "select 1;   |",
            "select 1; -- done|",
            "select 1;\n  |",
            "select 1;\r\n\r\n |",
            "select 1;\n\nselect * \n  from a\n where b;|",
            "select 1;| select 2",
            "select 1;;|",
        ] {
            assert!(follows(text, Dialect::Postgres), "{text:?}");
        }
    }

    #[test]
    fn an_unfinished_statement_keeps_its_indentation() {
        for text in [
            "select *\n  from a|",
            "select 1;\nselect *\n  from a|",
            "select ';|",
            "select 1 -- ;|",
            "select 1;\n  -- note|",
            "create function f() returns int as $$\nbegin\n  return 1;|",
            "|",
        ] {
            assert!(!follows(text, Dialect::Postgres), "{text:?}");
        }
        let trigger = "create trigger t after insert on a begin\n  delete from b;|";
        assert!(!follows(trigger, Dialect::Sqlite));
        let routine = "DELIMITER //\ncreate procedure p()\nbegin\n  select 1;|";
        assert!(!follows(routine, Dialect::MySql));
    }
}
