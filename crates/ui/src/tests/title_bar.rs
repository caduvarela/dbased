//! Our own title bar, forced on: the test display has no window manager to ask for it.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{click, launch, settle};
use crate::workspace::Workspace;

fn launch_with_title_bar(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (workspace, cx) = launch(cx);
    workspace.update(cx, |workspace, cx| workspace.force_title_bar(cx));
    cx.run_until_parked();
    (workspace, cx)
}

fn shown(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn open_menu(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<&'static str> {
    workspace.read_with(cx, |workspace, _| workspace.open_menu_title())
}

#[gpui::test]
fn the_menu_words_are_folded_behind_the_button(cx: &mut TestAppContext) {
    let (workspace, cx) = launch_with_title_bar(cx);

    assert!(shown("title-context", cx));
    assert!(shown("window-close", cx));
    assert!(!shown("menu-file", cx));

    click("menu-button", cx);
    assert_eq!(open_menu(&workspace, cx), Some("File"));
    assert!(shown("menu-file", cx));
    assert!(!shown("title-context", cx));

    click("menu-button", cx);
    assert_eq!(open_menu(&workspace, cx), None);
    assert!(shown("title-context", cx));
}

#[gpui::test]
fn another_menu_opens_from_the_unfolded_words(cx: &mut TestAppContext) {
    let (workspace, cx) = launch_with_title_bar(cx);

    click("menu-button", cx);
    click("menu-view", cx);

    assert_eq!(open_menu(&workspace, cx), Some("View"));
}

#[gpui::test]
fn f10_unfolds_the_menu_arrows_move_and_escape_folds_it(cx: &mut TestAppContext) {
    let (workspace, cx) = launch_with_title_bar(cx);

    cx.simulate_keystrokes("f10");
    settle(cx);
    assert_eq!(open_menu(&workspace, cx), Some("File"));
    assert!(shown("menu-help", cx));

    cx.simulate_keystrokes("right");
    settle(cx);
    assert_eq!(open_menu(&workspace, cx), Some("Edit"));

    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(open_menu(&workspace, cx), None);
    assert!(!shown("menu-file", cx));
    assert!(shown("title-context", cx));
}

// @NOTE: on Windows the system presses the button, through the area under it.
#[cfg(not(target_os = "windows"))]
#[gpui::test]
fn closing_from_the_bar_asks_about_an_open_transaction(cx: &mut TestAppContext) {
    let (workspace, cx) = launch_with_title_bar(cx);
    super::run_script(&workspace, "begin", cx);

    click("window-close", cx);

    assert!(super::dialog_open(cx));
    assert_eq!(cx.cx.windows().len(), 1);
}

#[gpui::test]
fn the_search_entry_opens_the_box_and_the_editor_gets_the_keyboard_back(cx: &mut TestAppContext) {
    let (workspace, cx) = launch_with_title_bar(cx);
    let editor = super::active_editor(&workspace, cx);
    editor.update_in(cx, |editor, window, cx| editor.focus(window, cx));

    click("search-entry", cx);
    assert!(super::dialog_open(cx));

    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!super::dialog_open(cx));
    assert!(editor.update_in(cx, |editor, window, cx| editor.is_focused(window, cx)));
}
