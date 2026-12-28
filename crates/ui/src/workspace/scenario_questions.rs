//! The screenshot scenarios of the dialogs that ask or tell something.

use dbased_commands::{ConnectionId, Event, TableName};
use gpui::{Action as _, Context, Window};

use super::{Workspace, scenario::Step};
use crate::actions::{CloseActiveTab, PreviewChanges, ShowAbout};

const POSTGRES: ConnectionId = ConnectionId(1);
const MYSQL: ConnectionId = ConnectionId(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestionShot {
    DeleteConnection,
    Discard,
    ClearHistory,
    HistoryOff,
    Unencrypted,
    AllColumns,
    Preview,
    About,
    Password,
    ChangesLost,
}

impl QuestionShot {
    pub const ALL: [(&'static str, Self); 10] = [
        ("ask-delete-connection", Self::DeleteConnection),
        ("ask-discard", Self::Discard),
        ("ask-clear-history", Self::ClearHistory),
        ("ask-history-off", Self::HistoryOff),
        ("ask-unencrypted", Self::Unencrypted),
        ("ask-all-columns", Self::AllColumns),
        ("preview-changes", Self::Preview),
        ("about-box", Self::About),
        ("password-prompt", Self::Password),
        ("lost-changes", Self::ChangesLost),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|(known, _)| *known == name)
            .map(|(_, shot)| shot)
    }

    /// `staged` is how a browse tab gets its edits.
    pub(super) fn steps(self, staged: Vec<Step>) -> Vec<Step> {
        use Step::*;
        match self {
            Self::DeleteConnection => vec![
                Connect,
                Workspace(|workspace, window, cx| {
                    workspace.confirm_delete(POSTGRES, window, cx);
                }),
            ],
            Self::Discard => {
                let mut steps = staged;
                steps.push(Do(|window, cx| {
                    window.dispatch_action(CloseActiveTab.boxed_clone(), cx);
                }));
                steps
            }
            Self::ClearHistory => vec![Workspace(|workspace, window, cx| {
                workspace.ask_to_clear_history(window, cx);
            })],
            Self::HistoryOff => vec![Workspace(|workspace, window, cx| {
                workspace.ask_to_set_history_keeping(false, window, cx);
            })],
            Self::Unencrypted => vec![Workspace(|workspace, window, cx| {
                workspace.confirm_unencrypted(POSTGRES, window, cx);
            })],
            Self::AllColumns => vec![
                Connect,
                Workspace(|workspace, window, cx| {
                    let table = TableName {
                        schema: "sales".to_string(),
                        name: "invoices".to_string(),
                    };
                    workspace.open_table(POSTGRES, table, window, cx);
                }),
                Workspace(|workspace, window, cx| {
                    if let Some(panel) = workspace.active_browse(cx) {
                        panel.update(cx, |panel, cx| panel.confirm_all_columns_key(window, cx));
                    }
                }),
            ],
            Self::Preview => {
                let mut steps = staged;
                steps.push(Do(|window, cx| {
                    window.dispatch_action(PreviewChanges.boxed_clone(), cx);
                }));
                steps
            }
            Self::About => vec![Do(|window, cx| {
                window.dispatch_action(ShowAbout.boxed_clone(), cx);
            })],
            Self::Password => vec![
                Workspace(|workspace, window, cx| {
                    workspace.open_connection_dialog(Some(MYSQL), window, cx);
                }),
                Workspace(forget_password),
                Workspace(|workspace, _, cx| workspace.connect(MYSQL, cx)),
            ],
            Self::ChangesLost => vec![Connect, Workspace(lose_changes)],
        }
    }
}

fn forget_password(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    if let Some(dialog) = workspace.connection_dialog() {
        dialog.update(cx, |dialog, cx| {
            dialog.set_save_password(false, cx);
            dialog.submit(window, cx);
        });
    }
}

fn lose_changes(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    if let Some(tab) = workspace.state.read(cx).tabs.active().map(|tab| tab.id) {
        let lost = Event::ChangesLost { tab, statements: 3 };
        workspace.apply_events(vec![lost], window, cx);
    }
}
