//! "Format SQL" through the real keymap over the real editor.

use dbased_commands::ConnectionId;
use gpui::{Entity, TestAppContext, VisualTestContext};
use gpui_component::input::EditorState;

use super::{active_editor, launch, settle};
use crate::{
    editor_panel::{EditorPanel, EditorPanelEvent},
    workspace::Workspace,
};

const FORMAT: &str = "shift-alt-f";

/// Puts `script` in the editor with the cursor or selection at `selection`.
fn write(
    workspace: &Entity<Workspace>,
    script: &str,
    selection: std::ops::Range<usize>,
    cx: &mut VisualTestContext,
) -> (Entity<EditorPanel>, Entity<EditorState>) {
    let panel = active_editor(workspace, cx);
    panel.update_in(cx, |panel, window, cx| {
        panel.set_text(script, window, cx);
        panel.focus(window, cx);
    });
    let editor = panel.read_with(cx, |panel, _| panel.editor().clone());
    editor.update(cx, |editor, cx| editor.set_selected_range(selection, cx));
    cx.run_until_parked();
    (panel, editor)
}

fn press(keystroke: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystroke);
    cx.run_until_parked();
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

fn notice(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    })
}

#[gpui::test]
fn the_whole_document_formats_and_one_undo_restores_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "select a,b   from t where a=1;\nselect 2";
    let at = script.find("where").unwrap_or_default() + 2;
    let (_, editor) = write(&workspace, script, at..at, cx);

    press(FORMAT, cx);

    let formatted = "SELECT a, b\nFROM t\nWHERE a = 1;\n\nSELECT 2";
    assert_eq!(text(&editor, cx), formatted);
    let expected = formatted.find("WHERE").unwrap_or_default() + 2;
    assert_eq!(cursor(&editor, cx), expected);

    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), script);
    assert_eq!(cursor(&editor, cx), at);
}

#[gpui::test]
fn a_selection_formats_at_its_indentation_and_stays_selected(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "select  1;\n    select a from t\nselect  3";
    let start = script.find("select a").unwrap_or_default();
    let end = start + "select a from t".len();
    let (_, editor) = write(&workspace, script, start..end, cx);

    press(FORMAT, cx);

    assert_eq!(
        text(&editor, cx),
        "select  1;\n    SELECT a\n    FROM t\nselect  3"
    );
    assert_eq!(selected(&editor, cx), "    SELECT a\n    FROM t");

    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), script);
    assert_eq!(selected(&editor, cx), "select a from t");
}

#[gpui::test]
fn formatted_text_is_left_untouched(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (_, editor) = write(&workspace, "select 1", 8..8, cx);
    press(FORMAT, cx);
    let revision = editor.read_with(cx, |editor, _| editor.text().clone());

    press(FORMAT, cx);
    press("ctrl-z", cx);

    // One undo goes back to before the only edit: the second press made none.
    assert_eq!(revision.to_string(), "SELECT 1");
    assert_eq!(text(&editor, cx), "select 1");
}

#[gpui::test]
fn what_is_not_understood_changes_nothing_and_says_why(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (_, editor) = write(&workspace, "grant  select on t to bob", 0..0, cx);

    press(FORMAT, cx);

    assert_eq!(text(&editor, cx), "grant  select on t to bob");
    assert_eq!(
        notice(&workspace, cx).as_deref(),
        Some("Not formatted: this SQL is not understood.")
    );
}

#[gpui::test]
fn crlf_lines_stay_crlf(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (_, editor) = write(&workspace, "select 1;\r\nselect a from t\r\n", 0..0, cx);

    press(FORMAT, cx);

    assert_eq!(text(&editor, cx), "SELECT 1;\r\n\r\nSELECT a\r\nFROM t\r\n");
}

#[gpui::test]
fn a_read_only_editor_is_left_alone(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (panel, editor) = write(&workspace, "select 1", 0..0, cx);

    // @NOTE: drawing the editor sets this from the element, so both happen before a draw.
    panel.update_in(cx, |panel, window, cx| {
        let editor = panel.editor().clone();
        editor.update(cx, |editor, cx| editor.set_readonly(true, cx));
        panel.format_sql(window, cx);
    });
    cx.run_until_parked();

    assert_eq!(text(&editor, cx), "select 1");
    assert_eq!(notice(&workspace, cx), None);
}

#[gpui::test]
fn the_dialect_is_the_one_of_the_tabs_connection(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (panel, editor) = write(&workspace, "select `a` from t", 0..0, cx);
    press(FORMAT, cx);
    // The first connection is Postgres, which has no backticks.
    assert_eq!(text(&editor, cx), "select `a` from t");

    panel.update(cx, |_, cx| {
        cx.emit(EditorPanelEvent::ConnectionPicked(ConnectionId(2)));
    });
    settle(cx);
    press(FORMAT, cx);

    assert_eq!(text(&editor, cx), "SELECT `a`\nFROM t");
}

#[gpui::test]
fn the_view_stays_on_the_cursor(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "select a from t;\n".repeat(200);
    let at = script.len() / 2 + 3;
    let (_, editor) = write(&workspace, &script, at..at, cx);
    let top = |cx: &mut VisualTestContext| {
        editor.read_with(cx, |editor, _| {
            let cursor = editor.cursor();
            editor
                .range_to_bounds(&(cursor..cursor))
                .map(|bounds| bounds.top())
        })
    };
    settle(cx);
    let before = top(cx);

    press(FORMAT, cx);
    settle(cx);

    let after = top(cx);
    assert!(before.is_some() && after.is_some(), "{before:?} {after:?}");
    let moved = before.zip(after).map(|(one, two)| (one - two).abs());
    assert!(moved.is_some_and(|moved| moved < gpui::px(1.)), "{moved:?}");
}

#[gpui::test]
fn a_large_document_formats_off_the_ui_thread(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let script = "select a, b from t where a = 1;\n".repeat(2_500);
    let (panel, editor) = write(&workspace, &script, 0..0, cx);

    // Text typed before the result arrives wins over it.
    panel.update_in(cx, |panel, window, cx| {
        panel.format_sql(window, cx);
        panel.set_text(&format!("{script}x"), window, cx);
    });
    cx.run_until_parked();
    assert_eq!(text(&editor, cx), format!("{script}x"));

    editor.update_in(cx, |editor, window, cx| {
        editor.set_value(script.clone(), window, cx);
        editor.focus(window, cx);
    });
    press(FORMAT, cx);
    assert!(text(&editor, cx).starts_with("SELECT a, b\nFROM t\nWHERE a = 1;\n\n"));
}
