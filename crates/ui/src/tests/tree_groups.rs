//! The groups of objects in the tree and their DDL tabs (docs/PROJECT.md 33.2): the real UI over
//! `FakeCore`.

use dbased_commands::{Command, DetailObject, MetadataNode, fake::FakeCore};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{Sent, commands, labels, launch_on, open_public, select, settle};
use crate::workspace::Workspace;

fn keys(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

fn open_row(workspace: &Entity<Workspace>, label: &str, cx: &mut VisualTestContext) {
    select(workspace, label, cx);
    keys("right", cx);
}

fn detail_objects(sent: &Sent) -> Vec<DetailObject> {
    commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::LoadDetails { object, .. } => Some(object),
            _ => None,
        })
        .collect()
}

fn group_loads(sent: &Sent) -> usize {
    commands(sent)
        .iter()
        .filter(|command| {
            matches!(
                command,
                Command::LoadChildren {
                    node: MetadataNode::Triggers { .. }
                        | MetadataNode::Sequences { .. }
                        | MetadataNode::Events { .. }
                        | MetadataNode::Roles,
                    ..
                }
            )
        })
        .count()
}

fn shown_ddl(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        let panel = workspace.active_routine(cx).expect("a DDL tab");
        let details = panel.read(cx).details().clone();
        details.read(cx).shown_ddl(cx).expect("a statement")
    })
}

#[gpui::test]
fn a_group_is_read_when_it_is_opened_and_an_item_opens_its_ddl(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    assert_eq!(group_loads(&sent), 0);

    open_row(&workspace, "Triggers", cx);
    assert_eq!(group_loads(&sent), 1);
    select(&workspace, "users_touch · users", cx);
    keys("enter", cx);

    assert!(shown_ddl(&workspace, cx).starts_with("CREATE TRIGGER users_touch"));
    assert!(matches!(
        detail_objects(&sent).as_slice(),
        [DetailObject::Trigger { .. }]
    ));

    // The same row goes back to the tab it has.
    select(&workspace, "users_touch · users", cx);
    keys("alt-enter", cx);
    assert_eq!(detail_objects(&sent).len(), 1);
}

#[gpui::test]
fn a_role_is_under_the_connection_and_its_tab_says_what_is_not_shown(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    open_row(&workspace, "Roles", cx);
    select(&workspace, "reporting", cx);
    keys("enter", cx);

    assert!(shown_ddl(&workspace, cx).contains("-- The password is not shown"));
    assert!(matches!(
        detail_objects(&sent).as_slice(),
        [DetailObject::Role { host: None, .. }]
    ));
    assert!(cx.debug_bounds("ddl-line").is_some());
}

#[gpui::test]
fn a_list_that_is_cut_says_so_in_the_tree(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    open_public(&workspace, cx);
    open_row(&workspace, "sales", cx);
    // The second schema's own group, after the one of `public`.
    let rows = labels(&workspace, cx);
    let index = rows.iter().rposition(|label| label == "Sequences");
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    tree.update_in(cx, |tree, window, cx| {
        tree.set_selected_index(index, cx);
        tree.focus(window, cx);
    });
    keys("right", cx);

    let rows = labels(&workspace, cx);
    assert!(
        rows.iter().any(|row| row == "Only the first 2 are shown"),
        "{rows:?}"
    );
}
