//! Where the keyboard can go, and that it is seen there (docs/PROJECT.md 33.7). A button
//! shows the ring whenever the keyboard focused it, because every one is made in `focus.rs`.

use std::path::Path;

use dbased_commands::{InstallKind, fake::FakeCore};
use gpui::{Action as _, FocusHandle, Modifiers, TestAppContext, VisualTestContext, point, px};

use super::background::{cancels, leave_a_run, open_list, pass, shown};
use super::foreign_keys::{USER_ID, on_screen, open_orders, select_cell};
use super::updates::{found, installed_as};
use super::{click, dialog_open, launch, launch_on, panel, press_key, settle};
use crate::actions::{ExportConnections, ImportConnections};

/// More stops than any screen has.
const MOST_STOPS: usize = 40;

#[test]
fn every_button_is_made_with_the_ring() {
    let mut without = Vec::new();
    find_plain_buttons(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut without,
    );

    assert!(
        without.is_empty(),
        "use crate::focus::button in {without:?}"
    );
}

fn find_plain_buttons(directory: &Path, found: &mut Vec<String>) {
    let entries = std::fs::read_dir(directory).unwrap_or_else(|error| panic!("{error}"));
    for entry in entries {
        let path = entry.unwrap_or_else(|error| panic!("{error}")).path();
        let name = path.file_name().map(|name| name.to_string_lossy());
        if name.is_some_and(|name| name == "focus.rs" || name == "tests") {
            continue;
        }
        if path.is_dir() {
            find_plain_buttons(&path, found);
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{error}"));
        let plain = source.match_indices("Button::new(").any(|(start, _)| {
            // @NOTE: `DropdownButton::new` wraps a button made elsewhere.
            let before = source[..start].chars().next_back();
            !before.is_some_and(|character| character.is_alphanumeric())
        });
        if plain {
            found.push(path.display().to_string());
        }
    }
}

/// `Tab` until the focus is back where it has been: the stops in order.
fn stops(cx: &mut VisualTestContext) -> Vec<FocusHandle> {
    let mut seen = Vec::new();
    for _ in 0..MOST_STOPS {
        press_key("tab", cx);
        let focused = cx.update(|window, cx| window.focused(cx));
        let focused = focused.expect("Tab never leaves the keyboard nowhere");
        if seen.contains(&focused) {
            return seen;
        }
        seen.push(focused);
    }
    panic!("Tab does not come round in {MOST_STOPS} presses");
}

fn focused(cx: &mut VisualTestContext) -> Option<FocusHandle> {
    cx.update(|window, cx| window.focused(cx))
}

/// `Tab` goes round the stops and `Shift+Tab` goes the same way back.
fn assert_round_trip(expected: usize, cx: &mut VisualTestContext) {
    let order = stops(cx);
    assert_eq!(order.len(), expected);

    // @NOTE: the last press above came back to the first stop.
    press_key("shift-tab", cx);
    assert_eq!(focused(cx).as_ref(), order.last());
}

#[gpui::test]
fn the_share_dialogs_are_walked_and_give_the_focus_back(cx: &mut TestAppContext) {
    let (_, cx) = launch(cx);
    settle(cx);
    let before = focused(cx);

    cx.update(|window, cx| window.dispatch_action(ExportConnections.boxed_clone(), cx));
    settle(cx);
    // @NOTE: the list, Cancel and Export, and the X of the dialog.
    assert_round_trip(4, cx);
    press_key("escape", cx);
    assert!(!dialog_open(cx));
    assert_eq!(focused(cx), before);

    cx.update(|window, cx| window.dispatch_action(ImportConnections.boxed_clone(), cx));
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|_| Some(vec!["//nonexistent/connections.toml".into()]));
    settle(cx);
    assert!(dialog_open(cx));
    assert_round_trip(4, cx);
    press_key("escape", cx);
    assert_eq!(focused(cx), before);
}

#[gpui::test]
fn a_switch_shows_its_ring_to_the_keyboard_only(cx: &mut TestAppContext) {
    const RING: &str = "focus-ring:settings-ask-query-name";
    let (_, cx) = launch(cx);
    settle(cx);
    press_key("ctrl-,", cx);
    assert!(!shown(RING, cx));

    let found = (0..MOST_STOPS).any(|_| {
        press_key("tab", cx);
        shown(RING, cx)
    });
    assert!(found, "Tab reaches the switch and marks it");

    cx.simulate_click(point(px(2.0), px(2.0)), Modifiers::none());
    settle(cx);
    assert!(!shown(RING, cx));
}

#[gpui::test]
fn the_buttons_of_the_background_list_answer_the_keyboard(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(Default::default(), cx);
    leave_a_run(&workspace, cx);
    pass(3, cx);
    let before = focused(cx);
    open_list(cx);
    let list = focused(cx);

    press_key("tab", cx);
    assert_ne!(focused(cx), list, "the line's button has the keyboard");
    press_key("enter", cx);
    assert_eq!(cancels(&sent), 1);
    assert!(
        shown("background-list", cx),
        "Enter pressed the button only"
    );

    press_key("escape", cx);
    assert!(!shown("background-list", cx));
    assert_eq!(focused(cx), before);
}

#[gpui::test]
fn the_update_panel_is_walked_and_gives_the_focus_back(cx: &mut TestAppContext) {
    let core: FakeCore = installed_as(InstallKind::Deb);
    let (_workspace, _sent, cx) = found(core, cx);
    let before = focused(cx);
    click("update-text", cx);
    let panel = focused(cx);

    press_key("tab", cx);
    assert_ne!(focused(cx), panel);
    press_key("escape", cx);

    assert!(!shown("update-panel", cx));
    assert_eq!(focused(cx), before);
}

#[gpui::test]
fn a_panel_keeps_the_keyboard_when_its_button_goes_away(cx: &mut TestAppContext) {
    let (_workspace, _sent, cx) = found(installed_as(InstallKind::Deb), cx);
    let before = focused(cx);
    click("update-text", cx);

    // @NOTE: downloading takes the button away, whichever way it was pressed.
    press_key("tab", cx);
    press_key("enter", cx);
    assert!(shown("update-panel", cx));
    press_key("escape", cx);

    assert!(!shown("update-panel", cx));
    assert_eq!(focused(cx), before);
}

#[gpui::test]
fn show_all_over_followed_rows_is_one_step_back_from_the_grid(cx: &mut TestAppContext) {
    const STRIP: &str = "filter-strip:users · id = 3";
    let (workspace, _sent, browse, cx) = open_orders(FakeCore::new(), cx);
    let orders = panel(&workspace, browse, cx);
    select_cell(&orders, 2, USER_ID, cx);
    press_key("f12", cx);
    assert!(on_screen(STRIP, cx));

    // @NOTE: the strip is drawn before the grid, so it is one step back.
    press_key("shift-tab", cx);
    press_key("space", cx);

    assert!(!on_screen(STRIP, cx), "Show all was pressed");
}
