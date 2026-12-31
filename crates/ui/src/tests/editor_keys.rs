//! Interaction tests of the SQL editor's own keys (word motion and deletion, statement
//! selection): the real keymap over the real input.

use std::ops::Range;

use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, VisualTestContext,
};
use gpui_base::input::AddCursorAbove;
use gpui_component::input::EditorState;

use super::{active_editor, launch};
use crate::workspace::Workspace;

const SCRIPT: &str = "select * from information_schema.tables";

/// Puts `script` in the editor with the cursor at its end.
fn write(
    workspace: &Entity<Workspace>,
    script: &str,
    cx: &mut VisualTestContext,
) -> Entity<EditorState> {
    let panel = active_editor(workspace, cx);
    panel.update_in(cx, |panel, window, cx| {
        panel.set_text(script, window, cx);
        panel.focus(window, cx);
    });
    let editor = panel.read_with(cx, |panel, _| panel.editor().clone());
    let end = script.len();
    editor.update(cx, |editor, cx| editor.set_selected_range(end..end, cx));
    cx.run_until_parked();
    editor
}

fn text(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| editor.value().to_string())
}

fn selected(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| editor.selected_value().to_string())
}

fn cursor(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> usize {
    editor.read_with(cx, |editor, _| editor.cursor())
}

fn press(keystroke: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystroke);
    cx.run_until_parked();
}

#[gpui::test]
fn ctrl_backspace_stops_at_the_dot_and_undoes_in_one_step(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, SCRIPT, cx);

    press("ctrl-backspace", cx);
    assert_eq!(text(&editor, cx), "select * from information_schema.");
    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), SCRIPT);

    editor.update(cx, |editor, cx| editor.set_selected_range(14..14, cx));
    press("ctrl-delete", cx);
    assert_eq!(text(&editor, cx), "select * from .tables");
}

#[gpui::test]
fn ctrl_arrows_move_and_extend_one_part_of_a_name_at_a_time(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, SCRIPT, cx);

    press("ctrl-left", cx);
    assert_eq!(cursor(&editor, cx), 33);
    press("ctrl-left", cx);
    assert_eq!(cursor(&editor, cx), 32);
    press("ctrl-left", cx);
    assert_eq!(cursor(&editor, cx), 14);
    press("ctrl-right", cx);
    assert_eq!(cursor(&editor, cx), 32);

    press("ctrl-shift-left", cx);
    assert_eq!(selected(&editor, cx), "information_schema");
    press("ctrl-shift-right", cx);
    assert_eq!(selected(&editor, cx), "");
    press("ctrl-shift-right", cx);
    press("ctrl-shift-right", cx);
    assert_eq!(selected(&editor, cx), ".tables");
}

#[gpui::test]
fn a_double_click_selects_one_part_of_a_name(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, SCRIPT, cx);
    let position = editor
        .read_with(cx, |editor, _| editor.range_to_bounds(&(35..36)))
        .expect("the text is painted")
        .center();

    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count,
        });
    }
    cx.run_until_parked();

    assert_eq!(selected(&editor, cx), "tables");
}

#[gpui::test]
fn alt_arrows_select_the_statements_in_order(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "select 1;\nselect 2;\nselect 3", cx);

    press("alt-up", cx);
    assert_eq!(selected(&editor, cx), "select 2");
    press("alt-up", cx);
    press("alt-up", cx);
    assert_eq!(selected(&editor, cx), "select 1");
    press("alt-down", cx);
    assert_eq!(selected(&editor, cx), "select 2");
    assert_eq!(text(&editor, cx), "select 1;\nselect 2;\nselect 3");
}

#[gpui::test]
fn alt_up_on_the_only_statement_selects_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, SCRIPT, cx);

    press("alt-up", cx);

    assert_eq!(selected(&editor, cx), SCRIPT);
}

/// Three lines, the middle one longer than its neighbours.
const LINES: &str = "select 1;\nselect 1234567;\nselect 3;";

fn put_cursor(editor: &Entity<EditorState>, offset: usize, cx: &mut VisualTestContext) {
    editor.update(cx, |editor, cx| {
        editor.set_selected_range(offset..offset, cx)
    });
    cx.run_until_parked();
}

#[gpui::test]
fn up_on_the_first_line_goes_to_its_start_and_down_on_the_last_to_its_end(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, LINES, cx);

    put_cursor(&editor, 4, cx);
    press("up", cx);
    assert_eq!(cursor(&editor, cx), 0);
    // The column to aim for is now the new one.
    press("down", cx);
    assert_eq!(cursor(&editor, cx), 10);

    put_cursor(&editor, 30, cx);
    press("down", cx);
    assert_eq!(cursor(&editor, cx), LINES.len());
    press("up", cx);
    assert_eq!(cursor(&editor, cx), 19);
}

#[gpui::test]
fn shift_up_and_down_extend_to_the_ends(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, LINES, cx);

    put_cursor(&editor, 6, cx);
    press("shift-up", cx);
    assert_eq!(selected(&editor, cx), "select");
    assert_eq!(cursor(&editor, cx), 0);
    press("shift-down", cx);
    assert_eq!(cursor(&editor, cx), 10);

    put_cursor(&editor, 30, cx);
    press("shift-down", cx);
    assert_eq!(selected(&editor, cx), "ct 3;");
    assert_eq!(cursor(&editor, cx), LINES.len());
}

#[gpui::test]
fn up_and_down_inside_the_text_keep_the_column(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, LINES, cx);

    put_cursor(&editor, 14, cx);
    press("up", cx);
    assert_eq!(cursor(&editor, cx), 4);
    press("down", cx);
    assert_eq!(cursor(&editor, cx), 14);
}

#[gpui::test]
fn a_soft_wrapped_line_counts_its_rows(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let long = "select aaaa, bbbb, cccc, dddd ".repeat(40);
    let editor = write(&workspace, &long, cx);

    // From the last row, Up is an ordinary move to the row above.
    press("up", cx);
    let above = cursor(&editor, cx);
    assert!(above > 0 && above < long.len(), "{above}");

    press("down", cx);
    press("down", cx);
    assert_eq!(cursor(&editor, cx), long.len());

    put_cursor(&editor, 5, cx);
    press("up", cx);
    assert_eq!(cursor(&editor, cx), 0);
}

#[gpui::test]
fn several_cursors_keep_the_input_behavior_until_escape(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, LINES, cx);
    put_cursor(&editor, 14, cx);

    // The added cursor is on the first line; Up leaves its column as the input does.
    press("ctrl-alt-up", cx);
    assert_eq!(cursors(&editor, cx), 2);
    press("up", cx);
    assert_eq!(cursor(&editor, cx), 4);

    press("escape", cx);
    assert_eq!(cursors(&editor, cx), 1);
    press("up", cx);
    assert_eq!(cursor(&editor, cx), 0);
}

fn select_bytes(editor: &Entity<EditorState>, range: Range<usize>, cx: &mut VisualTestContext) {
    editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn ctrl_arrows_move_the_selected_lines_and_one_undo_brings_them_back(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "aa\nbb\ncc", cx);
    select_bytes(&editor, 1..4, cx);

    press("ctrl-down", cx);
    assert_eq!(text(&editor, cx), "cc\naa\nbb");
    assert_eq!(selected(&editor, cx), "a\nb");

    press("ctrl-down", cx);
    assert_eq!(text(&editor, cx), "cc\naa\nbb");

    press("ctrl-up", cx);
    assert_eq!(text(&editor, cx), "aa\nbb\ncc");

    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), "cc\naa\nbb");
    assert_eq!(selected(&editor, cx), "a\nb");
}

#[gpui::test]
fn shift_alt_arrows_copy_the_line_instead_of_adding_a_cursor(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "aa\nbb", cx);
    put_cursor(&editor, 4, cx);

    press("shift-alt-down", cx);
    assert_eq!(text(&editor, cx), "aa\nbb\nbb");
    assert_eq!(cursor(&editor, cx), 7);

    press("shift-alt-up", cx);
    assert_eq!(text(&editor, cx), "aa\nbb\nbb\nbb");
    assert_eq!(cursor(&editor, cx), 7);

    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), "aa\nbb\nbb");
    assert_eq!(cursor(&editor, cx), 7);
    cx.simulate_input("x");
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), "aa\nbb\nbxb");
}

#[gpui::test]
fn moving_a_crlf_line_keeps_the_line_endings(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = write(&workspace, "aa\r\nbb\r\ncc", cx);
    put_cursor(&editor, 1, cx);

    press("ctrl-down", cx);

    assert_eq!(text(&editor, cx), "bb\r\naa\r\ncc");
    assert_eq!(cursor(&editor, cx), 5);
}

#[gpui::test]
fn the_view_follows_the_moved_lines(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = (0..200)
        .map(|line| format!("select {line};\n"))
        .collect::<String>();
    let editor = write(&workspace, &script, cx);
    put_cursor(&editor, 0, cx);
    let shows = |offset: usize, cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| {
            editor.range_to_bounds(&(offset..offset)).is_some()
        })
    };

    for _ in 0..100 {
        press("ctrl-down", cx);
    }
    let at = cursor(&editor, cx);
    assert!(shows(at, cx), "after moving down");

    // Three selected lines, taken further in each direction.
    select_bytes(&editor, 0..30, cx);
    for _ in 0..100 {
        press("ctrl-down", cx);
    }
    let at = cursor(&editor, cx);
    assert!(shows(at, cx), "after moving a selection down");
    for _ in 0..80 {
        press("ctrl-up", cx);
    }
    let at = cursor(&editor, cx);
    assert!(shows(at, cx), "after moving a selection up");
}

#[gpui::test]
fn enter_after_a_finished_statement_starts_at_column_zero(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let query = "select * \n  from app.logs \n where user_id is not null;";
    let editor = write(&workspace, query, cx);

    press("enter", cx);
    assert_eq!(text(&editor, cx), format!("{query}\n"));
    press("enter", cx);
    assert_eq!(text(&editor, cx), format!("{query}\n\n"));
    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), format!("{query}\n"));

    let unfinished = "select * \n  from app.logs";
    let editor = write(&workspace, unfinished, cx);
    press("enter", cx);
    assert_eq!(text(&editor, cx), format!("{unfinished}\n  "));
}

#[gpui::test]
fn ctrl_backspace_over_a_line_break_keeps_the_word(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "select * \n  from \n  app.users;";
    let editor = write(&workspace, script, cx);
    let line = script.find("app").unwrap_or_default();
    editor.update(cx, |editor, cx| editor.set_selected_range(line..line, cx));

    press("ctrl-backspace", cx);
    assert_eq!(text(&editor, cx), "select * \n  fromapp.users;");
    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), script);

    let from_end = script.find(" \n  app").unwrap_or_default();
    editor.update(cx, |editor, cx| {
        editor.set_selected_range(from_end..from_end, cx)
    });
    press("ctrl-delete", cx);
    assert_eq!(text(&editor, cx), "select * \n  fromapp.users;");
}

#[gpui::test]
fn ctrl_backspace_acts_at_every_cursor_and_undoes_in_one_step(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "select a.id\nselect b.id";
    let editor = write(&workspace, script, cx);
    put_cursor(&editor, script.len(), cx);

    // @NOTE: dispatched, as not every platform has keys for it.
    cx.dispatch_action(AddCursorAbove);
    cx.run_until_parked();
    press("ctrl-backspace", cx);
    assert_eq!(text(&editor, cx), "select a.\nselect b.");
    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), script);
    assert_eq!(cursors(&editor, cx), 2);
}

fn cursors(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> usize {
    editor.read_with(cx, |editor, _| editor.selections().len())
}

#[gpui::test]
fn deleting_at_several_cursors_stops_at_line_breaks_too(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "from\n  one\nfrom\n  two";
    let editor = write(&workspace, script, cx);
    let columns = [(7..7, false), (script.len() - 3..script.len() - 3, false)];
    editor.update(cx, |editor, cx| editor.set_selections(columns.to_vec(), cx));
    cx.run_until_parked();

    press("ctrl-backspace", cx);
    assert_eq!(text(&editor, cx), "fromone\nfromtwo");
    assert_eq!(cursors(&editor, cx), 2);
    cx.simulate_input(" ");
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), "from one\nfrom two");
    press("ctrl-z", cx);
    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), script);
}

#[gpui::test]
fn ctrl_slash_and_ctrl_semicolon_comment_lines_and_back(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "select *\n  from a;";
    let commented = "-- select *\n--   from a;";
    let editor = write(&workspace, script, cx);

    for keys in ["ctrl-/", "ctrl-;"] {
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(0..script.len(), cx)
        });
        press(keys, cx);
        assert_eq!(text(&editor, cx), commented, "{keys}");
        assert_eq!(selected(&editor, cx), commented, "{keys}");
        press(keys, cx);
        assert_eq!(text(&editor, cx), script, "{keys}");
        press("ctrl-z", cx);
        assert_eq!(text(&editor, cx), commented, "{keys}");
        press("ctrl-z", cx);
        assert_eq!(text(&editor, cx), script, "{keys}");
    }
}
