//! Quitting and deleting a connection ask before they drop staged row changes, a typed
//! cell or an open transaction, once and naming all of it (docs/PROJECT.md 9.1).

use dbased_commands::{BrowseId, ConnectionId};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{
    browse_ids, confirm_alert, dialog_open, launch, open_public, open_with_enter, panel, run_script,
};
use crate::{browse_panel::BrowsePanel, workspace::Workspace};

const FIRST: ConnectionId = ConnectionId(1);

/// Opens `public.users`, after starting a transaction in the editor tab if asked.
fn users(
    with_transaction: bool,
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    Entity<BrowsePanel>,
    BrowseId,
    &mut VisualTestContext,
) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    if with_transaction {
        workspace.update_in(cx, |workspace, _, cx| workspace.new_tab(cx));
        cx.run_until_parked();
        run_script(&workspace, "begin", cx);
    }
    super::select(&workspace, "users", cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let panel = panel(&workspace, browse, cx);
    (workspace, panel, browse, cx)
}

/// Opens the field over the first email and types in it, without leaving it.
fn type_in_cell(panel: &Entity<BrowsePanel>, typed: &str, cx: &mut VisualTestContext) {
    let table = panel.read_with(cx, |panel, _| panel.table().expect("a grid").clone());
    table.update(cx, |table, cx| table.set_selected_cell(0, 1, cx));
    panel.update_in(cx, |panel, window, cx| panel.focus(window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("f2");
    cx.run_until_parked();
    cx.simulate_input(typed);
    cx.run_until_parked();
    assert!(panel.read_with(cx, |panel, _| panel.is_editing()));
}

fn stage_one_cell(panel: &Entity<BrowsePanel>, cx: &mut VisualTestContext) {
    type_in_cell(panel, "!", cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn warning(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).work_at_risk(None).consequence()
    })
}

fn delete_message(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        let confirmation = workspace.state().read(cx).delete_confirmation(FIRST);
        confirmation.expect("the connection").message()
    })
}

fn confirm_delete(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.confirm_delete(FIRST, window, cx);
    });
    cx.run_until_parked();
}

fn press(keystroke: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystroke);
    cx.run_until_parked();
}

/// Asks to close the window, which must answer with a dialog.
fn quit_asks(cx: &mut VisualTestContext) {
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    assert!(dialog_open(cx));
}

/// Dismisses the dialog on top and says whether another one was under it.
fn only_one_dialog(cx: &mut VisualTestContext) -> bool {
    press("escape", cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    !dialog_open(cx)
}

#[gpui::test]
fn quitting_with_staged_changes_asks_and_names_the_table(cx: &mut TestAppContext) {
    let (workspace, panel, _browse, cx) = users(false, cx);
    stage_one_cell(&panel, cx);

    quit_asks(cx);
    assert_eq!(
        warning(&workspace, cx),
        "1 staged change in public.users has not been applied and will be lost."
    );
    assert!(only_one_dialog(cx));

    quit_asks(cx);
    confirm_alert(cx);
    assert!(cx.cx.windows().is_empty());
}

#[gpui::test]
fn quitting_with_a_typed_cell_still_open_asks(cx: &mut TestAppContext) {
    let (workspace, panel, browse, cx) = users(false, cx);
    type_in_cell(&panel, "!", cx);

    quit_asks(cx);

    let staged = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).staged_change_count(browse)
    });
    assert_eq!(staged, 1);
}

#[gpui::test]
fn quitting_with_an_untouched_cell_open_closes_at_once(cx: &mut TestAppContext) {
    let (_workspace, panel, _browse, cx) = users(false, cx);
    type_in_cell(&panel, "", cx);

    assert!(cx.simulate_close());
}

#[gpui::test]
fn quitting_with_changes_and_a_transaction_asks_once_about_both(cx: &mut TestAppContext) {
    let (workspace, panel, _browse, cx) = users(true, cx);
    stage_one_cell(&panel, cx);

    quit_asks(cx);
    // Asking again must not stack a second dialog.
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    assert_eq!(
        warning(&workspace, cx),
        "1 staged change in public.users has not been applied and will be lost."
    );
    // The same dialog names the transaction and asks what to do with it.
    assert!(cx.debug_bounds("leave-dialog").is_some());
    assert!(cx.debug_bounds("leave-row").is_some());
    assert!(only_one_dialog(cx));
}

#[gpui::test]
fn deleting_a_connection_names_its_staged_changes(cx: &mut TestAppContext) {
    let (workspace, panel, _browse, cx) = users(false, cx);
    type_in_cell(&panel, "!", cx);

    confirm_delete(&workspace, cx);

    assert!(dialog_open(cx));
    assert!(
        delete_message(&workspace, cx)
            .ends_with("1 staged change in public.users has not been applied and will be lost.")
    );
    assert!(only_one_dialog(cx));
    assert_eq!(browse_ids(&workspace, cx).len(), 1);
}

#[gpui::test]
fn deleting_a_connection_with_changes_and_a_transaction_asks_once(cx: &mut TestAppContext) {
    let (workspace, panel, _browse, cx) = users(true, cx);
    stage_one_cell(&panel, cx);

    confirm_delete(&workspace, cx);

    assert!(delete_message(&workspace, cx).ends_with("has not been applied and will be lost."));
    assert!(cx.debug_bounds("leave-row").is_some());
    super::click("leave-rollback", cx);
    assert!(!dialog_open(cx));
    assert!(browse_ids(&workspace, cx).is_empty());
}
