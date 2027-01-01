//! The screenshots of following foreign keys (docs/PROJECT.md 33.1).

use dbased_commands::{ConnectionId, TableName};
use gpui::{Context, Window};

use super::{Workspace, scenario::Step};

const USER_ID: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyShot {
    Arrow,
    Filtered,
    Several,
}

/// What a scenario does with the keys on screen.
#[derive(Debug, Clone, Copy)]
pub enum KeyStep {
    OpenOrders,
    SelectUser,
    Follow,
}

impl KeyShot {
    pub const ALL: [(&'static str, Self); 3] = [
        ("keys-arrow", Self::Arrow),
        ("keys-filtered", Self::Filtered),
        ("keys-several", Self::Several),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|(known, _)| *known == name)
            .map(|(_, shot)| shot)
    }

    pub(super) fn steps(self) -> Vec<Step> {
        use Step::{Connect, ExpandPublic, Keys};
        let mut steps = vec![
            Connect,
            ExpandPublic,
            Keys(KeyStep::OpenOrders),
            Keys(KeyStep::SelectUser),
        ];
        if self != Self::Arrow {
            steps.push(Keys(KeyStep::Follow));
        }
        steps
    }
}

impl Workspace {
    pub(super) fn apply_key_step(
        &mut self,
        step: KeyStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match step {
            KeyStep::OpenOrders => {
                let orders = TableName {
                    schema: "public".to_string(),
                    name: "orders".to_string(),
                };
                self.open_table(ConnectionId(1), orders, window, cx);
            }
            KeyStep::SelectUser => self.select_browse_cell(2, USER_ID, window, cx),
            KeyStep::Follow => self.follow_key(false, window, cx),
        }
    }
}
