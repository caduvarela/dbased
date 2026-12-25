//! Interaction tests for the explorer's automatic refresh (docs/PROJECT.md 4.2, 7.1,
//! layer 2): the real UI over `FakeCore`.

use dbased_commands::{ConnectionId, ConnectionState};
use gpui::{Entity, TestAppContext, VisualTestContext};
use gpui_component::WindowExt as _;

use super::connection::forget_password_of_second;
use super::{labels, launch, open_public, run_script};
use crate::workspace::Workspace;

fn selected_label(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        let explorer = workspace.explorer().read(cx);
        let item = explorer.tree().read(cx).selected_item()?;
        Some(item.label.to_string())
    })
}

#[gpui::test]
fn a_created_table_appears_in_the_open_schema_and_the_selection_stays(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    assert!(labels(&workspace, cx).contains(&"orders".to_string()));
    assert!(!labels(&workspace, cx).contains(&"fresh".to_string()));
    assert_eq!(selected_label(&workspace, cx).as_deref(), Some("public"));

    run_script(&workspace, "create table fresh (a int)", cx);

    let shown = labels(&workspace, cx);
    assert!(shown.contains(&"fresh".to_string()), "{shown:?}");
    assert!(shown.contains(&"orders".to_string()), "{shown:?}");
    assert_eq!(selected_label(&workspace, cx).as_deref(), Some("public"));
}

#[gpui::test]
fn a_select_leaves_the_tree_alone(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_public(&workspace, cx);
    let before = labels(&workspace, cx);
    run_script(&workspace, "select 3", cx);
    assert_eq!(labels(&workspace, cx), before);
}

#[gpui::test]
fn expanding_a_connection_without_a_saved_password_opens_the_prompt(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    forget_password_of_second(&workspace, cx);
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update_in(cx, |tree, window, cx| {
        tree.set_selected_index(Some(1), cx);
        tree.focus(window, cx);
    });
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    let prompt = workspace
        .read_with(cx, |workspace, _| workspace.password_dialog())
        .expect("a password dialog");
    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    assert_eq!(notice, None);

    let input = prompt.read_with(cx, |prompt, _| prompt.input().clone());
    input.update_in(cx, |input, window, cx| input.set_value("typed", window, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    let state = workspace.read_with(cx, |workspace, cx| {
        workspace
            .state()
            .read(cx)
            .connections
            .get(ConnectionId(2))
            .map(|connection| connection.state)
    });
    assert_eq!(state, Some(ConnectionState::Connected));
    let shown = labels(&workspace, cx);
    assert!(
        shown.contains(&"sales".to_string()),
        "the expansion went on: {shown:?}"
    );
}
