//! Connect, disconnect, edit and delete act on the explorer's selection, else on the
//! connection of the tab on screen.

use dbased_commands::ConnectionState;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{click, connection_state, dialog_open, launch, select, settle, tab_count};
use crate::{registry::ActionId, workspace::Workspace};

/// The title a menu would show for `id`, if it is not the action's own, and whether the
/// entry is enabled.
fn entry(
    workspace: &Entity<Workspace>,
    id: ActionId,
    cx: &mut VisualTestContext,
) -> (Option<String>, bool) {
    workspace.update_in(cx, |workspace, window, cx| {
        let edit = workspace.edit_targets(window, cx);
        let state = workspace.entry_state(id, edit, cx);
        (state.title.map(|title| title.to_string()), state.enabled)
    })
}

fn named(title: &str) -> Option<String> {
    Some(title.to_string())
}

#[gpui::test]
fn with_nothing_selected_the_entries_name_the_tabs_connection(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);

    assert_eq!(
        entry(&workspace, ActionId::Connect, cx),
        (named("Connect Local Postgres"), true)
    );
    assert_eq!(
        entry(&workspace, ActionId::EditConnection, cx),
        (named("Edit Local Postgres…"), true)
    );
    assert_eq!(
        entry(&workspace, ActionId::DeleteConnection, cx),
        (named("Delete Local Postgres…"), true)
    );
    assert!(!entry(&workspace, ActionId::Disconnect, cx).1);
}

#[gpui::test]
fn the_shortcuts_and_the_toolbar_act_on_the_tabs_connection(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);

    cx.simulate_keystrokes("ctrl-shift-o");
    settle(cx);
    assert_eq!(
        connection_state(&workspace, 1, cx),
        Some(ConnectionState::Connected)
    );
    assert_eq!(
        entry(&workspace, ActionId::Disconnect, cx),
        (named("Disconnect Local Postgres"), true)
    );
    click("connection-toggle", cx);
    assert_eq!(
        connection_state(&workspace, 1, cx),
        Some(ConnectionState::Disconnected)
    );
}

#[gpui::test]
fn the_explorer_selection_comes_before_the_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let other = super::labels(&workspace, cx)[1].clone();

    select(&workspace, &other, cx);

    assert_eq!(
        entry(&workspace, ActionId::Connect, cx),
        (Some(format!("Connect {other}")), true)
    );
}

#[gpui::test]
fn deleting_the_tabs_connection_still_asks_first(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);

    workspace.update_in(cx, |_, window, cx| {
        window.dispatch_action(Box::new(crate::actions::DeleteSelectedConnection), cx);
    });
    settle(cx);

    assert!(dialog_open(cx));
    assert_eq!(tab_count(&workspace, cx), 1);
}

#[gpui::test]
fn without_a_tab_or_a_selection_there_is_nothing_to_act_on(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    cx.simulate_keystrokes("ctrl-w");
    settle(cx);

    for id in [
        ActionId::Connect,
        ActionId::Disconnect,
        ActionId::EditConnection,
        ActionId::DeleteConnection,
    ] {
        assert_eq!(entry(&workspace, id, cx), (None, false), "{id:?}");
    }
}
