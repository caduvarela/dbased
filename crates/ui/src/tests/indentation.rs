//! Indentation through the real keymap over the real editor.

use dbased_commands::{Command, SettingValue, SettingsTable, fake::FakeCore};
use dbased_sql::Indentation;
use gpui::{ClipboardItem, Entity, TestAppContext, VisualTestContext};
use gpui_component::input::EditorState;

use super::{active_editor, click, commands, launch, launch_on, settle};
use crate::{editor_panel::EditorPanel, settings::Setting, workspace::Workspace};

const TWO_SPACES: &str = "create table t (\n  a int,\n  b int\n);\n";
const TABS: &str = "select\n\ta,\n\tb\nfrom t\n";

/// Puts `script` in the editor with the cursor at `cursor`.
fn write(
    workspace: &Entity<Workspace>,
    script: &str,
    cursor: usize,
    cx: &mut VisualTestContext,
) -> (Entity<EditorPanel>, Entity<EditorState>) {
    let panel = active_editor(workspace, cx);
    panel.update_in(cx, |panel, window, cx| {
        panel.set_text(script, window, cx);
        panel.focus(window, cx);
    });
    let editor = panel.read_with(cx, |panel, _| panel.editor().clone());
    editor.update(cx, |editor, cx| {
        editor.set_selected_range(cursor..cursor, cx)
    });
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

fn set(workspace: &Entity<Workspace>, setting: Setting, cx: &mut VisualTestContext) {
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.change_setting(setting, window, cx);
    });
    cx.run_until_parked();
}

/// What Tab writes at the start of an empty last line, undone afterwards.
fn tab_writes(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    let before = text(editor, cx);
    let end = before.len();
    editor.update(cx, |editor, cx| editor.set_selected_range(end..end, cx));
    press("tab", cx);
    let written = text(editor, cx)[end..].to_string();
    press("ctrl-z", cx);
    written
}

#[gpui::test]
fn tab_shift_tab_and_enter_follow_the_size(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (_, editor) = write(&workspace, "", 0, cx);
    assert_eq!(tab_writes(&editor, cx), "    ", "the default");

    for size in [2, 3, 4, 8] {
        set(&workspace, Setting::TabSize(size), cx);
        let unit = " ".repeat(usize::from(size));
        write(&workspace, "a", 0, cx);

        press("tab", cx);
        assert_eq!(text(&editor, cx), format!("{unit}a"));
        press("end enter", cx);
        assert_eq!(text(&editor, cx), format!("{unit}a\n{unit}"));
        press("shift-tab", cx);
        assert_eq!(text(&editor, cx), format!("{unit}a\n"));
    }
}

#[gpui::test]
fn a_text_that_is_indented_keeps_its_own_size(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (panel, editor) = write(&workspace, TWO_SPACES, 0, cx);
    assert_eq!(tab_writes(&editor, cx), "  ");

    set(&workspace, Setting::TabSize(8), cx);
    assert_eq!(tab_writes(&editor, cx), "  ");
    set(&workspace, Setting::AdaptIndentation(false), cx);
    assert_eq!(tab_writes(&editor, cx), " ".repeat(8));
    set(&workspace, Setting::AdaptIndentation(true), cx);
    assert_eq!(tab_writes(&editor, cx), "  ");

    panel.update(cx, |panel, cx| panel.choose_indentation(Some(3), cx));
    assert_eq!(tab_writes(&editor, cx), "   ");
    panel.update(cx, |panel, cx| panel.choose_indentation(None, cx));
    assert_eq!(tab_writes(&editor, cx), "  ");

    // Typing does not change it.
    write(&workspace, "", 0, cx);
    cx.simulate_input("a\n    b\n    c\nd\n");
    cx.run_until_parked();
    let unit = panel.read_with(cx, |panel, cx| panel.indentation_view(cx).unit);
    assert_eq!(unit, Indentation::Spaces(8));
}

#[gpui::test]
fn tab_characters_are_followed_and_can_always_be_outdented(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (_, editor) = write(&workspace, TABS, 0, cx);
    assert_eq!(tab_writes(&editor, cx), "\t");

    set(&workspace, Setting::AdaptIndentation(false), cx);
    assert_eq!(tab_writes(&editor, cx), "    ");
    let at = TABS.find('a').unwrap_or_default();
    editor.update(cx, |editor, cx| editor.set_selected_range(at..at, cx));
    press("shift-tab", cx);
    assert_eq!(text(&editor, cx), "select\na,\n\tb\nfrom t\n");
    press("ctrl-z", cx);
    assert_eq!(text(&editor, cx), TABS);
}

#[gpui::test]
fn a_text_pasted_into_an_empty_tab_is_adopted(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (_, editor) = write(&workspace, "", 0, cx);

    cx.write_to_clipboard(ClipboardItem::new_string(TWO_SPACES.to_string()));
    press("ctrl-v", cx);

    assert_eq!(text(&editor, cx), TWO_SPACES);
    assert_eq!(tab_writes(&editor, cx), "  ");
}

#[gpui::test]
fn a_restored_text_is_adopted_when_it_is_shown(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let (panel, editor) = write(&workspace, "", 0, cx);

    panel.update(cx, |panel, cx| {
        panel.restore_content(TWO_SPACES.into(), Default::default(), cx);
    });
    settle(cx);

    assert_eq!(text(&editor, cx), TWO_SPACES);
    assert_eq!(tab_writes(&editor, cx), "  ");
}

#[gpui::test]
fn format_sql_uses_the_size_of_the_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    set(&workspace, Setting::TabSize(2), cx);
    let (_, editor) = write(&workspace, "select a from t where b and c", 0, cx);

    press("shift-alt-f", cx);

    assert_eq!(text(&editor, cx), "SELECT a\nFROM t\nWHERE b\n  AND c");
}

#[gpui::test]
fn the_dialog_and_the_status_bar_offer_the_indentation(cx: &mut TestAppContext) {
    let (_workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    assert!(cx.debug_bounds("status-indentation").is_some());

    cx.simulate_keystrokes("ctrl-,");
    settle(cx);
    click("settings-adapt-indentation", cx);

    let saved = commands(&sent).into_iter().any(|command| {
        matches!(
            command,
            Command::SaveSetting { table: SettingsTable::Appearance, key, value, .. }
                if key == "adapt_indentation" && value == SettingValue::Boolean(false)
        )
    });
    assert!(saved);
}
