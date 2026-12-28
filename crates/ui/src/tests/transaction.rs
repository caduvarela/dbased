//! The guards around an open transaction (docs/PROJECT.md 9.1, Part 27): every action that
//! would release a tab's session asks Commit, Roll back or Cancel first.

mod controls;

use dbased_commands::{Command, ConnectionId, ConnectionState, TransactionEnd, fake::FakeCore};
use gpui::{Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};

use super::{
    Sent, active_editor, click, commands, connection_state, dialog_open, launch_on, open_dialog,
    run_script, set_text, settle, tab_count,
};
use crate::{
    connection_dialog::Field, editor_panel::EditorPanelEvent, state::TabStatus,
    workspace::Workspace,
};

const FIRST: ConnectionId = ConnectionId(1);

type Launched<'a> = (Entity<Workspace>, Sent, &'a mut VisualTestContext);

fn begin_on(core: FakeCore, cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(core, cx);
    run_script(&workspace, "begin;\nupdate users set id = 1", cx);
    assert_eq!(status(&workspace, cx), Some(TabStatus::InTransaction));
    (workspace, sent, cx)
}

fn begin(cx: &mut TestAppContext) -> Launched<'_> {
    begin_on(FakeCore::new(), cx)
}

fn status(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<TabStatus> {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.tab_status(state.tabs.active_id()?)
    })
}

/// Presses and releases each key: a button answers on the release.
fn press(keystrokes: &'static str, cx: &mut VisualTestContext) {
    for typed in keystrokes.split(' ') {
        let keystroke = Keystroke::parse(typed).unwrap_or_else(|error| panic!("{error}"));
        cx.simulate_keystrokes(typed);
        cx.simulate_event(KeyUpEvent { keystroke });
        settle(cx);
    }
}

/// The transactions ended, and whether each was committed.
fn ended(sent: &Sent) -> Vec<TransactionEnd> {
    let ends = commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::EndTransaction { end, .. } => Some(end),
            _ => None,
        });
    ends.collect()
}

/// Whether the departure happened.
#[derive(Debug, Clone, Copy)]
enum Leave {
    CloseTab,
    CloseButton,
    Disconnect,
    Delete,
    Save,
    Quit,
}

const LEAVES: [Leave; 6] = [
    Leave::CloseTab,
    Leave::CloseButton,
    Leave::Disconnect,
    Leave::Delete,
    Leave::Save,
    Leave::Quit,
];

impl Leave {
    fn ask(self, workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
        match self {
            Leave::CloseTab => press("ctrl-w", cx),
            Leave::CloseButton => click("close-transaction-tab", cx),
            Leave::Disconnect => press("ctrl-alt-o", cx),
            Leave::Delete => {
                workspace.update_in(cx, |workspace, window, cx| {
                    workspace.confirm_delete(FIRST, window, cx);
                });
                settle(cx);
            }
            Leave::Save => {
                let dialog = open_dialog(workspace, Some(FIRST), cx);
                set_text(&dialog, Field::Host, "elsewhere", cx);
                click("save-connection", cx);
            }
            Leave::Quit => {
                assert!(!cx.simulate_close());
                settle(cx);
            }
        }
    }

    fn happened(
        self,
        workspace: &Entity<Workspace>,
        sent: &Sent,
        cx: &mut VisualTestContext,
    ) -> bool {
        let sent = commands(sent);
        match self {
            Leave::CloseTab | Leave::CloseButton => sent
                .iter()
                .any(|command| matches!(command, Command::CloseTab { .. })),
            Leave::Disconnect => {
                connection_state(workspace, FIRST.0, cx) == Some(ConnectionState::Disconnected)
            }
            Leave::Delete => sent
                .iter()
                .any(|command| matches!(command, Command::DeleteConnection { .. })),
            Leave::Save => sent
                .iter()
                .any(|command| matches!(command, Command::SaveConnection { .. })),
            Leave::Quit => cx.cx.windows().is_empty(),
        }
    }
}

#[gpui::test]
fn cancel_and_every_key_leave_everything_as_it_was(cx: &mut TestAppContext) {
    for leave in LEAVES {
        let mut cx = cx.new_app();
        let (workspace, sent, cx) = begin(&mut cx);
        for dismiss in [Some("enter"), Some("escape"), None] {
            leave.ask(&workspace, cx);
            assert!(cx.debug_bounds("leave-dialog").is_some(), "{leave:?}");
            match dismiss {
                Some(key) => press(key, cx),
                None => click("leave-cancel", cx),
            }
            assert!(
                cx.debug_bounds("leave-dialog").is_none(),
                "{leave:?} {dismiss:?}"
            );
            if matches!(leave, Leave::Save) {
                press("escape", cx);
            }
        }
        assert!(ended(&sent).is_empty(), "{leave:?}");
        assert!(!leave.happened(&workspace, &sent, cx), "{leave:?}");
        assert_eq!(status(&workspace, cx), Some(TabStatus::InTransaction));
    }
}

#[gpui::test]
fn commit_or_roll_back_ends_the_transaction_and_then_leaves(cx: &mut TestAppContext) {
    let answers = [
        ("leave-commit", TransactionEnd::Commit),
        ("leave-rollback", TransactionEnd::Rollback),
    ];
    for leave in LEAVES {
        for (button, end) in answers {
            let mut cx = cx.new_app();
            let (workspace, sent, cx) = begin(&mut cx);

            leave.ask(&workspace, cx);
            click(button, cx);

            assert_eq!(ended(&sent), [end], "{leave:?}");
            assert!(leave.happened(&workspace, &sent, cx), "{leave:?} {button}");
        }
    }
}

#[gpui::test]
fn a_failed_commit_keeps_everything_open_and_says_why(cx: &mut TestAppContext) {
    for leave in LEAVES {
        let mut cx = cx.new_app();
        let (workspace, sent, cx) = begin_on(FakeCore::new().with_failing_commit(), &mut cx);

        leave.ask(&workspace, cx);
        click("leave-commit", cx);

        assert!(cx.debug_bounds("transaction-notice").is_some(), "{leave:?}");
        assert!(!leave.happened(&workspace, &sent, cx), "{leave:?}");
        assert_eq!(status(&workspace, cx), Some(TabStatus::InTransaction));
        // Enter does not dismiss what the user may not have read.
        press("enter", cx);
        assert!(cx.debug_bounds("transaction-notice").is_some(), "{leave:?}");
        click("notice-ok", cx);
        assert!(cx.debug_bounds("transaction-notice").is_none(), "{leave:?}");
    }
}

#[gpui::test]
fn one_dialog_lists_every_tab_with_a_transaction(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = begin(cx);
    press("ctrl-t", cx);
    run_script(&workspace, "begin", cx);
    assert_eq!(tab_count(&workspace, cx), 2);

    assert!(!cx.simulate_close());
    settle(cx);
    let lines = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        state.tabs_at_stake(&crate::state::Departure::Quit).len()
    });
    assert_eq!(lines, 2);
    click("leave-commit", cx);

    assert_eq!(ended(&sent), [TransactionEnd::Commit; 2]);
    assert!(cx.cx.windows().is_empty());
}

#[gpui::test]
fn a_tab_without_a_transaction_closes_without_asking(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "select 1", cx);
    assert!(cx.debug_bounds("close-transaction-tab").is_none());

    press("ctrl-w", cx);

    assert!(!dialog_open(cx));
    assert_eq!(tab_count(&workspace, cx), 0);
}

#[gpui::test]
fn the_selector_cannot_move_a_tab_out_of_its_transaction(cx: &mut TestAppContext) {
    let (workspace, _, cx) = begin(cx);
    let editor = active_editor(&workspace, cx);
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
