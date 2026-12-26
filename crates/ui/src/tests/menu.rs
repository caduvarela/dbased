//! The menu bar and the right-click menus, driven by keyboard and pointer.

use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};

use super::{active_editor, click, dialog_open, labels, launch, open_public, settle, tab_count};
use crate::workspace::Workspace;

fn open_menu(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<&'static str> {
    workspace.read_with(cx, |workspace, _| workspace.open_menu_title())
}

fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    settle(cx);
}

/// Opens a menu with the pointer, unfolding the words first where our title bar hides them.
fn click_menu(
    workspace: &Entity<Workspace>,
    selector: &'static str,
    title: &str,
    cx: &mut VisualTestContext,
) {
    if cx.debug_bounds(selector).is_none() {
        click("menu-button", cx);
    }
    if open_menu(workspace, cx) != Some(title) {
        click(selector, cx);
    }
    assert_eq!(open_menu(workspace, cx), Some(title));
}

fn right_click(selector: &'static str, cx: &mut VisualTestContext) {
    let position = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"))
        .center();
    cx.simulate_mouse_down(position, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(position, MouseButton::Right, Modifiers::none());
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

    click_menu(&workspace, "menu-file", "File", cx);
    keys("down enter", cx);

    assert_eq!(open_menu(&workspace, cx), None);
    assert_eq!(tab_count(&workspace, cx), tabs + 1);
}

#[gpui::test]
fn the_view_menu_hides_and_shows_the_explorer(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);

    click_menu(&workspace, "menu-view", "View", cx);
    keys("down down down enter", cx);
    assert!(!workspace.read_with(cx, |workspace, _| workspace.explorer_shown()));

    keys("ctrl-shift-e", cx);
    assert!(workspace.read_with(cx, |workspace, _| workspace.explorer_shown()));
}

#[gpui::test]
fn right_clicking_a_connection_opens_a_query_tab_on_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    let tabs = tab_count(&workspace, cx);

    right_click("explorer-row-0", cx);
    keys("down enter", cx);

    assert_eq!(tab_count(&workspace, cx), tabs + 1);
}

#[gpui::test]
fn right_clicking_a_table_offers_to_open_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    let row = labels(&workspace, cx)
        .iter()
        .position(|label| label == "users")
        .unwrap_or_else(|| panic!("users is in the tree"));
    assert_eq!(row, 3);

    right_click("explorer-row-3", cx);
    keys("down enter", cx);

    let browses = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).browses.iter().count()
    });
    assert_eq!(browses, 1);
}

#[gpui::test]
fn quitting_from_the_menu_keeps_the_close_guard(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    super::run_script(&workspace, "begin", cx);

    keys("ctrl-q", cx);

    assert!(dialog_open(cx));
}
