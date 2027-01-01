//! The screenshots of the groups of the tree and of their DDL tab (docs/PROJECT.md 33.2).

use dbased_commands::ConnectionId;
use gpui::{Context, Window};

use super::scenario::Step;
use crate::state::{NodeKey, SourceObject};

const POSTGRES: ConnectionId = ConnectionId(1);
const MYSQL: ConnectionId = ConnectionId(2);

/// What one of the pictures shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupShot {
    Postgres,
    MySql,
    /// The DDL tab of a role with a password and settings.
    Ddl,
    Menu,
}

pub(super) fn steps(shot: GroupShot) -> Vec<Step> {
    use Step::*;
    let open = match shot {
        GroupShot::MySql => Workspace(open_mysql),
        _ => Workspace(open_postgres),
    };
    let connection = match shot {
        GroupShot::MySql => Workspace(|workspace, _, cx| workspace.connect(MYSQL, cx)),
        _ => Connect,
    };
    let mut steps = vec![connection, open];
    match shot {
        GroupShot::Ddl => steps.push(Workspace(open_role)),
        GroupShot::Menu => steps.push(RightClick(TRIGGER_ROW)),
        GroupShot::Postgres | GroupShot::MySql => {}
    }
    steps
}

/// Where the trigger of `public` is drawn.
const TRIGGER_ROW: (f32, f32) = (140.0, 269.0);

fn open_postgres(
    workspace: &mut super::Workspace,
    _: &mut Window,
    cx: &mut Context<super::Workspace>,
) {
    let connection = POSTGRES;
    let public = || "public".to_string();
    let sales = || "sales".to_string();
    open_all(
        workspace,
        [
            NodeKey::Connection(connection),
            NodeKey::Schema {
                connection,
                schema: public(),
            },
            NodeKey::Triggers {
                connection,
                schema: public(),
            },
            NodeKey::Sequences {
                connection,
                schema: public(),
            },
            NodeKey::Schema {
                connection,
                schema: sales(),
            },
            NodeKey::Sequences {
                connection,
                schema: sales(),
            },
            NodeKey::Roles(connection),
        ],
        cx,
    );
}

fn open_mysql(
    workspace: &mut super::Workspace,
    _: &mut Window,
    cx: &mut Context<super::Workspace>,
) {
    let connection = MYSQL;
    let public = || "public".to_string();
    let sales = || "sales".to_string();
    open_all(
        workspace,
        [
            NodeKey::Connection(connection),
            NodeKey::Schema {
                connection,
                schema: public(),
            },
            NodeKey::Triggers {
                connection,
                schema: public(),
            },
            NodeKey::Events {
                connection,
                schema: public(),
            },
            NodeKey::Schema {
                connection,
                schema: sales(),
            },
            NodeKey::Triggers {
                connection,
                schema: sales(),
            },
            NodeKey::Events {
                connection,
                schema: sales(),
            },
            NodeKey::Roles(connection),
        ],
        cx,
    );
}

fn open_all<const COUNT: usize>(
    workspace: &mut super::Workspace,
    keys: [NodeKey; COUNT],
    cx: &mut Context<super::Workspace>,
) {
    for key in keys {
        let commands = workspace.state.update(cx, |state, cx| {
            cx.notify();
            state.open_node(&key)
        });
        workspace.dispatch(commands, cx);
    }
}

fn open_role(
    workspace: &mut super::Workspace,
    window: &mut Window,
    cx: &mut Context<super::Workspace>,
) {
    let role = SourceObject::Role {
        name: "reporting".to_string(),
        host: None,
    };
    workspace.open_routine(POSTGRES, role, window, cx);
}
