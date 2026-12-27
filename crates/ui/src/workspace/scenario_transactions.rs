//! The transaction screenshot scenarios (docs/PROJECT.md Part 27).

use std::time::Duration;

use dbased_commands::{ConnectionId, Event};
use gpui::{Action as _, Context, Window};

use super::{Workspace, scenario::Step};
use crate::{
    actions::{CloseActiveTab, EditSelectedConnection, NewTab, Quit, UseTransactionSmart},
    connection_dialog::DialogTab,
};

const MYSQL: ConnectionId = ConnectionId(2);
// @NOTE: in the fixed 1440x900 scenario window; update them with the layout.
const MODE_MENU: (f32, f32) = (640.0, 87.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionShot {
    Open,
    Old,
    Aborted,
    ModeMenu,
    Settings,
    Close,
    CloseSeveral,
    Implicit,
    Narrow,
}

impl TransactionShot {
    pub const ALL: [(&'static str, Self); 9] = [
        ("transaction-open", Self::Open),
        ("transaction-old", Self::Old),
        ("transaction-aborted", Self::Aborted),
        ("transaction-mode-menu", Self::ModeMenu),
        ("transaction-settings", Self::Settings),
        ("transaction-close", Self::Close),
        ("transaction-close-several", Self::CloseSeveral),
        ("transaction-implicit", Self::Implicit),
        ("transaction-narrow", Self::Narrow),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|(known, _)| *known == name)
            .map(|(_, shot)| shot)
    }

    pub(super) fn steps(self) -> Vec<Step> {
        use Step::*;
        let smart = Do(|window, cx| window.dispatch_action(UseTransactionSmart.boxed_clone(), cx));
        let writes = "update users set nickname = null;\nselect 3;\ndelete from users where id = 7";
        let mut steps = vec![Connect, smart, Sql(writes), RunAll];
        match self {
            Self::Open => {}
            Self::Old => steps.push(AgeTransaction(25)),
            Self::Aborted => {
                steps.extend([Sql("fail missing_column"), RunAll]);
            }
            Self::ModeMenu => steps.push(Click(MODE_MENU)),
            Self::Settings => {
                return vec![
                    Do(|window, cx| {
                        window.dispatch_action(EditSelectedConnection.boxed_clone(), cx);
                    }),
                    ShowTab(DialogTab::Environment),
                ];
            }
            Self::Close => steps.push(Do(|window, cx| {
                window.dispatch_action(CloseActiveTab.boxed_clone(), cx);
            })),
            Self::CloseSeveral => steps.extend([
                Do(|window, cx| window.dispatch_action(NewTab.boxed_clone(), cx)),
                Sql("begin;\nupdate orders set total = 0"),
                RunAll,
                Do(|window, cx| window.dispatch_action(Quit.boxed_clone(), cx)),
            ]),
            Self::Implicit => {
                return vec![
                    Connect,
                    UseConnection(MYSQL),
                    Do(|window, cx| {
                        window.dispatch_action(UseTransactionSmart.boxed_clone(), cx);
                    }),
                    Sql(writes),
                    RunAll,
                    Sql("drop table old_users"),
                    RunAll,
                ];
            }
            Self::Narrow => steps.extend([AgeTransaction(25), Resize(760.0)]),
        }
        steps
    }
}

impl Workspace {
    pub(super) fn age_transaction(
        &mut self,
        minutes: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.read(cx);
        let Some(tab) = state.tabs.active() else {
            return;
        };
        let Some(open) = tab.transaction else {
            return;
        };
        let mut info = open.info;
        info.opened_at -= Duration::from_secs(minutes * 60);
        let older = Event::TransactionChanged {
            tab: tab.id,
            transaction: Some(info),
        };
        self.apply_events(vec![older], window, cx);
    }

    pub(super) fn use_connection(&mut self, connection: ConnectionId, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor(cx) else {
            return;
        };
        editor.update(cx, |_, cx| {
            cx.emit(crate::editor_panel::EditorPanelEvent::ConnectionPicked(
                connection,
            ));
        });
    }
}
