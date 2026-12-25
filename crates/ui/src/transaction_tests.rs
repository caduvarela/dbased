//! The guards around an open transaction (docs/PROJECT.md 9.1): every action that would release
//! a tab's session asks first.

use dbased_commands::{ConnectionId, ConnectionState};
use gpui::{Entity, TestAppContext, VisualTestContext};
use gpui_component::WindowExt as _;

use crate::{
    editor_panel::{EditorPanelEvent, RunMode},
    state::TabStatus,
    tests::launch,
    workspace::Workspace,
};

const FIRST: ConnectionId = ConnectionId(1);

fn begin(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "begin", cx);
    assert_eq!(status(&workspace, cx), Some(TabStatus::InTransaction));
    (workspace, cx)
}

fn run_script(workspace: &Entity<Workspace>, script: &str, cx: &mut VisualTestContext) {
    let editor = workspace
        .read_with(cx, |workspace, cx| workspace.active_editor(cx))
        .expect("an editor");
    editor.update_in(cx, |editor, window, cx| editor.set_text(script, window, cx));
    workspace.update(cx, |workspace, cx| workspace.run(RunMode::All, cx));
    cx.run_until_parked();
}

fn status(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<TabStatus> {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.tab_status(state.tabs.active_id()?)
    })
}

fn tab_count(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    workspace.read_with(cx, |workspace, cx| workspace.state().read(cx).tabs.len())
}

fn connection_state(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<ConnectionState> {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.connections.state_of(Some(FIRST))
    })
}

fn dialog_open(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

fn press(keystroke: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystroke);
    cx.run_until_parked();
}

#[gpui::test]
fn the_selector_cannot_move_a_tab_out_of_its_transaction(cx: &mut TestAppContext) {
    let (workspace, cx) = begin(cx);
    let editor = workspace
        .read_with(cx, |workspace, cx| workspace.active_editor(cx))
        .expect("an editor");
    let tab = editor.read_with(cx, |editor, _| editor.tab());
    let blocked = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).connection_switch_block(tab)
    });
    assert!(blocked.is_some_and(|reason| reason.contains("Commit or roll back")));

    editor.update(cx, |_, cx| {
        cx.emit(EditorPanelEvent::ConnectionPicked(ConnectionId(2)));
    });
    cx.run_until_parked();
    assert_eq!(editor.read_with(cx, |editor, _| editor.tab()), tab);

    run_script(&workspace, "commit", cx);
    assert_eq!(status(&workspace, cx), Some(TabStatus::Connected));
    let blocked = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).connection_switch_block(tab)
    });
    assert_eq!(blocked, None);
}

#[gpui::test]
fn closing_a_tab_in_a_transaction_asks_first(cx: &mut TestAppContext) {
    let (workspace, cx) = begin(cx);

    press("ctrl-w", cx);
    assert!(dialog_open(cx));
    press("escape", cx);
    assert_eq!(tab_count(&workspace, cx), 1);
    assert_eq!(status(&workspace, cx), Some(TabStatus::InTransaction));

    press("ctrl-w", cx);
    press("enter", cx);
    assert_eq!(tab_count(&workspace, cx), 0);
}

#[gpui::test]
fn the_close_button_of_a_tab_in_a_transaction_asks_first(cx: &mut TestAppContext) {
    let (workspace, cx) = begin(cx);

    let button = cx
        .debug_bounds("close-transaction-tab")
        .expect("the tab draws its own close button");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();

    assert!(dialog_open(cx));
    assert_eq!(tab_count(&workspace, cx), 1);
    press("enter", cx);
    assert_eq!(tab_count(&workspace, cx), 0);
}

#[gpui::test]
fn a_tab_without_a_transaction_closes_without_asking(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 1", cx);
    assert!(cx.debug_bounds("close-transaction-tab").is_none());

    press("ctrl-w", cx);

    assert!(!dialog_open(cx));
    assert_eq!(tab_count(&workspace, cx), 0);
}

#[gpui::test]
fn disconnecting_with_a_transaction_asks_first(cx: &mut TestAppContext) {
    let (workspace, cx) = begin(cx);
    let disconnect = |cx: &mut VisualTestContext| {
        workspace.update_in(cx, |workspace, window, cx| {
            workspace.disconnect(FIRST, window, cx);
        });
        cx.run_until_parked();
    };

    disconnect(cx);
    assert!(dialog_open(cx));
    press("escape", cx);
    assert_eq!(
        connection_state(&workspace, cx),
        Some(ConnectionState::Connected)
    );

    disconnect(cx);
    press("enter", cx);
    assert_eq!(
        connection_state(&workspace, cx),
        Some(ConnectionState::Disconnected)
    );
    assert_eq!(status(&workspace, cx), Some(TabStatus::NotConnected));
}

#[gpui::test]
fn deleting_a_connection_names_the_transactions_it_rolls_back(cx: &mut TestAppContext) {
    let (workspace, cx) = begin(cx);

    let message = workspace.read_with(cx, |workspace, cx| {
        let confirmation = workspace.state().read(cx).delete_confirmation(FIRST);
        confirmation.map(|confirmation| confirmation.message())
    });

    assert!(
        message.is_some_and(|text| text.ends_with("The open transaction will be rolled back."))
    );
}

#[gpui::test]
fn closing_the_window_in_a_transaction_asks_first(cx: &mut TestAppContext) {
    let (workspace, cx) = begin(cx);

    assert!(!cx.simulate_close());
    cx.run_until_parked();
    assert!(dialog_open(cx));
    press("escape", cx);
    assert_eq!(tab_count(&workspace, cx), 1);

    run_script(&workspace, "rollback", cx);
    assert!(cx.simulate_close());
}

#[gpui::test]
fn confirming_the_quit_closes_the_window(cx: &mut TestAppContext) {
    let (_workspace, cx) = begin(cx);

    assert!(!cx.simulate_close());
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    assert!(cx.cx.windows().is_empty());
}
