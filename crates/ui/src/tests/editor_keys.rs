//! Interaction tests of the SQL editor's own keys (word motion and deletion, statement
//! selection): the real keymap over the real input.

use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, VisualTestContext,
};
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
