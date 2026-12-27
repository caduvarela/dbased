//! The two tabs of the connection dialog (docs/PROJECT.md 16.4).

use dbased_commands::{ConnectionId, DatabaseKind, fake::FakeCore};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{Sent, click, commands, dialog_open, launch, launch_on, open_dialog, set_text, settle};
use crate::{
    connection_dialog::{ConnectionDialog, DialogTab, EnvironmentPick, Field},
    state::EnvironmentChoice,
};

const FIRST: ConnectionId = ConnectionId(1);

fn tab_of(dialog: &Entity<ConnectionDialog>, cx: &mut VisualTestContext) -> DialogTab {
    dialog.read_with(cx, |dialog, _| dialog.tab())
}

fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    settle(cx);
}

fn focused(dialog: &Entity<ConnectionDialog>, field: Field, cx: &mut VisualTestContext) -> bool {
    let input = dialog.read_with(cx, |dialog, _| dialog.input(field).clone());
    input.update_in(cx, |input, window, cx| {
        gpui::Focusable::focus_handle(input, cx).is_focused(window)
    })
}

fn choose_custom(dialog: &Entity<ConnectionDialog>, cx: &mut VisualTestContext) {
    let pick = EnvironmentPick::Choice(EnvironmentChoice::Custom);
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.pick_environment(pick, window, cx);
    });
    settle(cx);
}

fn saves(sent: &Sent) -> usize {
    commands(sent)
        .iter()
        .filter(|command| matches!(command, dbased_commands::Command::SaveConnection { .. }))
        .count()
}

#[gpui::test]
fn each_tab_shows_only_its_own_fields(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_dialog(&workspace, None, cx);
    assert!(cx.debug_bounds("field-Host").is_some());
    assert!(cx.debug_bounds("confirm-writes").is_none());

    click("tab-environment-settings", cx);
    assert!(cx.debug_bounds("confirm-writes").is_some());
    assert!(cx.debug_bounds("field-Host").is_none());

    click("tab-connection", cx);
    assert!(cx.debug_bounds("field-Host").is_some());
}

#[gpui::test]
fn switching_tabs_does_not_move_the_buttons(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_dialog(&workspace, None, cx);
    for kind in [DatabaseKind::Postgres, DatabaseKind::Sqlite] {
        dialog.update_in(cx, |dialog, window, cx| {
            dialog.set_kind(kind, window, cx);
            dialog.show_tab(DialogTab::Connection, window, cx);
        });
        settle(cx);
        let before = cx.debug_bounds("save-connection").expect("Save");
        click("tab-environment-settings", cx);
        assert_eq!(cx.debug_bounds("save-connection"), Some(before), "{kind:?}");
        choose_custom(&dialog, cx);
        let custom = cx.debug_bounds("save-connection").expect("Save");
        click("tab-connection", cx);
        assert_eq!(cx.debug_bounds("save-connection"), Some(custom), "{kind:?}");
    }
}

#[gpui::test]
fn the_tabs_are_reached_with_tab_and_changed_with_arrows(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_dialog(&workspace, None, cx);
    assert!(focused(&dialog, Field::Name, cx));

    keys("shift-tab right", cx);
    assert_eq!(tab_of(&dialog, cx), DialogTab::Ssh);
    keys("right right", cx);
    assert_eq!(tab_of(&dialog, cx), DialogTab::Environment);
    keys("left left", cx);
    assert_eq!(tab_of(&dialog, cx), DialogTab::Connection);
    keys("tab", cx);
    assert!(focused(&dialog, Field::Name, cx));
}

#[gpui::test]
fn ctrl_tab_changes_tabs_from_a_field(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_dialog(&workspace, None, cx);
    keys("ctrl-tab", cx);
    assert_eq!(tab_of(&dialog, cx), DialogTab::Ssh);
    keys("ctrl-tab", cx);
    assert_eq!(tab_of(&dialog, cx), DialogTab::Environment);
    keys("ctrl-tab", cx);
    assert_eq!(tab_of(&dialog, cx), DialogTab::Connection);
    keys("ctrl-shift-tab", cx);
    assert_eq!(tab_of(&dialog, cx), DialogTab::Environment);
    keys("ctrl-tab", cx);
    assert!(focused(&dialog, Field::Name, cx));
}

#[gpui::test]
fn the_focus_never_lands_on_the_hidden_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_dialog(&workspace, None, cx);
    click("tab-environment-settings", cx);
    for _ in 0..12 {
        keys("tab", cx);
        for field in [Field::Name, Field::Host, Field::Password] {
            assert!(!focused(&dialog, field, cx), "{field:?}");
        }
    }
}

#[gpui::test]
fn enter_saves_from_the_environment_tab(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_dialog(&workspace, Some(FIRST), cx);
    click("tab-environment-settings", cx);
    keys("enter", cx);
    assert_eq!(saves(&sent), 1);
    assert!(!dialog_open(cx));
}

#[gpui::test]
fn an_error_on_the_other_tab_shows_it_and_focuses_the_field(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = open_dialog(&workspace, Some(FIRST), cx);
    click("tab-environment-settings", cx);
    choose_custom(&dialog, cx);
    click("tab-connection", cx);
    click("save-connection", cx);
    assert_eq!(tab_of(&dialog, cx), DialogTab::Environment);
    assert!(focused(&dialog, Field::CustomName, cx));

    set_text(&dialog, Field::CustomName, "QA", cx);
    set_text(&dialog, Field::Name, "", cx);
    click("save-connection", cx);
    assert_eq!(tab_of(&dialog, cx), DialogTab::Connection);
    assert!(focused(&dialog, Field::Name, cx));
    assert_eq!(saves(&sent), 0);
}
