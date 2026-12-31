//! The screenshot of the explorer's marks and pinned path (docs/PROJECT.md 32.3, 32.4).

use dbased_commands::ConnectionId;
use gpui::{Context, ScrollStrategy, Window};

use super::scenario::Step;
use crate::{look::Density, settings::Setting, state::NodeKey};

const DEVELOPMENT: ConnectionId = ConnectionId(1);
const STAGING: ConnectionId = ConnectionId(2);

pub(super) fn steps(density: Density) -> Vec<Step> {
    use Step::*;
    vec![
        Set(Setting::Density(density)),
        Workspace(|workspace, _, cx| {
            for id in 1..=3 {
                workspace.connect(ConnectionId(id), cx);
            }
        }),
        Workspace(|workspace, _, cx| {
            open(workspace, NodeKey::Connection(DEVELOPMENT), cx);
            open(
                workspace,
                NodeKey::Schema {
                    connection: DEVELOPMENT,
                    schema: "generated".to_string(),
                },
                cx,
            );
        }),
        OpenUsers,
        Do(|window, cx| window.dispatch_action(Box::new(crate::actions::NewTab), cx)),
        UseConnection(STAGING),
        Sql("select 24"),
        RunAll,
        Workspace(scroll),
    ]
}

fn open(workspace: &mut super::Workspace, key: NodeKey, cx: &mut Context<super::Workspace>) {
    let commands = workspace.state.update(cx, |state, cx| {
        cx.notify();
        state.open_node(&key)
    });
    workspace.dispatch(commands, cx);
}

/// To the end: the last tables of the schema, under their pinned path, then the other
/// connections.
fn scroll(workspace: &mut super::Workspace, _: &mut Window, cx: &mut Context<super::Workspace>) {
    let tree = workspace.explorer.read(cx).tree().clone();
    tree.update(cx, |tree, cx| {
        let rows = (0..).map_while(|index| tree.entry(index)).count();
        tree.scroll_handle()
            .scroll_to_item_strict(rows.saturating_sub(1), ScrollStrategy::Top);
        cx.notify();
    });
}
