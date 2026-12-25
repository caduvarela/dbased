//! The menu bar, driven by keyboard and pointer.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{active_editor, click, dialog_open, launch, settle, tab_count};
use crate::workspace::Workspace;

fn open_menu(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<&'static str> {
    workspace.read_with(cx, |workspace, _| workspace.open_menu_title())
}

fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    settle(cx);
}

fn editor_focused(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    let editor = active_editor(workspace, cx);
    editor.update_in(cx, |editor, window, cx| editor.is_focused(window, cx))
}

#[gpui::test]
fn f10_opens_the_menus_and_the_arrows_move_between_them(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);

    keys("f10", cx);
    assert_eq!(open_menu(&workspace, cx), Some("File"));
    keys("right", cx);
    assert_eq!(open_menu(&workspace, cx), Some("Edit"));
    keys("left left", cx);
    assert_eq!(open_menu(&workspace, cx), Some("Help"));
    keys("f10", cx);
    assert_eq!(open_menu(&workspace, cx), None);
}

#[gpui::test]
fn escape_closes_the_menu_and_gives_the_editor_its_focus_back(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    keys("ctrl-t", cx);
    assert!(editor_focused(&workspace, cx));

    keys("f10 right", cx);
    assert!(!editor_focused(&workspace, cx));
    keys("escape", cx);

    assert_eq!(open_menu(&workspace, cx), None);
    assert!(editor_focused(&workspace, cx));
}

#[gpui::test]
fn a_menu_entry_runs_its_action(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let tabs = tab_count(&workspace, cx);

    click("menu-file", cx);
    assert_eq!(open_menu(&workspace, cx), Some("File"));
    keys("down enter", cx);

    assert_eq!(open_menu(&workspace, cx), None);
    assert_eq!(tab_count(&workspace, cx), tabs + 1);
}

#[gpui::test]
fn the_view_menu_hides_and_shows_the_explorer(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);

    click("menu-view", cx);
    keys("down enter", cx);
    assert!(!workspace.read_with(cx, |workspace, _| workspace.explorer_shown()));

    keys("ctrl-shift-e", cx);
    assert!(workspace.read_with(cx, |workspace, _| workspace.explorer_shown()));
}

#[gpui::test]
fn quitting_from_the_menu_keeps_the_close_guard(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    super::run_script(&workspace, "begin", cx);

    keys("ctrl-q", cx);

    assert!(dialog_open(cx));
}
