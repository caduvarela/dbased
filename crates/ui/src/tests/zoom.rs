//! Editor zoom through the real keymap (docs/PROJECT.md 9.4).

use dbased_commands::{Command, SettingValue, fake::FakeCore};
use gpui::{Entity, TestAppContext, VisualTestContext};
use gpui_component::ActiveTheme as _;

use super::{
    Sent, active_editor, browse_ids, click, commands, launch, launch_on, open_public,
    open_with_enter, panel, settle,
};
use crate::{registry::ActionId, workspace::Workspace};

fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    settle(cx);
}

fn size(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> u16 {
    let setting = workspace.read_with(cx, |workspace, _| workspace.settings().editor_font_size);
    let shown = cx.update(|_, cx| cx.theme().mono_font_size.as_f32());
    assert_eq!(f32::from(setting), shown, "the theme follows the setting");
    setting
}

fn saved_sizes(sent: &Sent) -> Vec<SettingValue> {
    commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::SaveSetting { key, value, .. } if key == "editor_font_size" => Some(value),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn every_spelling_of_the_keys_zooms(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let mut expected = 13;
    for keystroke in ["ctrl-+", "ctrl-=", "ctrl-shift-+", "ctrl-add"] {
        keys(keystroke, cx);
        expected += 1;
        assert_eq!(size(&workspace, cx), expected, "{keystroke}");
    }
    for keystroke in ["ctrl--", "ctrl-subtract"] {
        keys(keystroke, cx);
        expected -= 1;
        assert_eq!(size(&workspace, cx), expected, "{keystroke}");
    }
    keys("ctrl-0", cx);
    assert_eq!(size(&workspace, cx), 13);
}

#[gpui::test]
fn a_held_key_stops_at_the_ends_and_writes_once(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);

    for _ in 0..40 {
        cx.simulate_keystrokes("ctrl-+");
    }
    assert_eq!(size(&workspace, cx), 40);
    assert!(saved_sizes(&sent).is_empty(), "not while the key repeats");
    settle(cx);
    assert_eq!(saved_sizes(&sent), vec![SettingValue::Integer(40)]);
    let available = |id, cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| workspace.is_available_for_test(id, cx))
    };
    assert!(!available(ActionId::ZoomIn, cx));
    assert!(available(ActionId::ZoomOut, cx));

    keys("ctrl-+", cx);
    assert_eq!(saved_sizes(&sent).len(), 1, "nothing at the end");

    for _ in 0..40 {
        cx.simulate_keystrokes("ctrl--");
    }
    settle(cx);
    assert_eq!(size(&workspace, cx), 8);
    assert!(!available(ActionId::ZoomOut, cx));
    assert_eq!(saved_sizes(&sent).last(), Some(&SettingValue::Integer(8)));
}

#[gpui::test]
fn the_size_is_shared_by_every_tab_and_shown_by_the_settings(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    keys("ctrl-+", cx);
    keys("ctrl-t", cx);
    keys("ctrl-+", cx);
    keys("ctrl-tab", cx);
    assert_eq!(size(&workspace, cx), 15);

    keys("ctrl-,", cx);
    keys("ctrl-+", cx);
    assert_eq!(size(&workspace, cx), 15, "a dialog keeps the size");
    click("font-larger", cx);
    assert_eq!(size(&workspace, cx), 16);
}

#[gpui::test]
fn closing_right_after_a_zoom_still_writes_it(cx: &mut TestAppContext) {
    let (_, sent, cx) = launch_on(FakeCore::new(), cx);
    cx.simulate_keystrokes("ctrl-+ ctrl-q");
    cx.run_until_parked();
    assert_eq!(saved_sizes(&sent), vec![SettingValue::Integer(14)]);
}

#[gpui::test]
fn the_grid_and_the_explorer_do_not_zoom(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    keys("ctrl-shift-e", cx);
    keys("ctrl-+", cx);
    assert_eq!(size(&workspace, cx), 13);

    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    keys("ctrl-+", cx);
    assert_eq!(size(&workspace, cx), 13);
    let users = panel(&workspace, browse_ids(&workspace, cx)[0], cx);
    let grid = users.read_with(cx, |panel, _| panel.table().expect("a grid").clone());
    grid.update(cx, |grid, cx| grid.set_selected_cell(0, 1, cx));
    users.update_in(cx, |panel, window, cx| panel.focus(window, cx));
    cx.run_until_parked();
    keys("f2", cx);
    keys("ctrl-+", cx);
    assert_eq!(size(&workspace, cx), 13, "nor the open cell");
}

#[gpui::test]
fn the_line_under_the_cursor_stays_in_view(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let editor = active_editor(&workspace, cx);
    let text = "select 1;\n".repeat(200);
    let end = text.len();
    editor.update_in(cx, |editor, window, cx| {
        editor.set_text(&text, window, cx);
        editor.focus(window, cx);
    });
    let state = editor.read_with(cx, |editor, _| editor.editor().clone());
    state.update(cx, |state, cx| state.set_selected_range(end..end, cx));
    keys("left right", cx);

    for _ in 0..27 {
        keys("ctrl-+", cx);
    }

    assert_eq!(size(&workspace, cx), 40);
    state.read_with(cx, |state, _| {
        let geometry = state.prepaint_caret_geometry().expect("a caret");
        let caret = geometry.cursor_bounds();
        let view = geometry.input_bounds();
        let top = caret.top() + geometry.scroll_offset().y;
        assert!(
            top >= view.top() && top + caret.size.height <= view.bottom(),
            "{caret:?} {view:?}"
        );
    });
}
