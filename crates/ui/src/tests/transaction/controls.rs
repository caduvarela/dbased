//! The controls of a tab's transaction: the toolbar, the mode, progress, the notices and the
//! question before MySQL saves what waits.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use dbased_commands::{
    COMMAND_CAPACITY, Command, ConnectionId, CoreLink, EVENT_CAPACITY, ErrorInfo, ErrorKind, Event,
    LimitKey, TransactionMode, bridge, fake::FakeCore,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{ended, press};
use crate::{
    editor_panel::EditorPanelEvent,
    registry::ActionId,
    tests::{
        Sent, active_editor, click, commands, dialog_open, launch_on, launch_over, open_dialog,
        run_script, settle,
    },
    workspace::Workspace,
};

const MYSQL: ConnectionId = ConnectionId(2);

fn shown(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

/// Picks an entry of the toolbar's mode menu, which the Query menu and the box share.
fn choose(mode: TransactionMode, cx: &mut VisualTestContext) {
    use crate::actions::{UseTransactionManual, UseTransactionOff, UseTransactionSmart};
    match mode {
        TransactionMode::Off => cx.dispatch_action(UseTransactionOff),
        TransactionMode::Smart => cx.dispatch_action(UseTransactionSmart),
        TransactionMode::Manual => cx.dispatch_action(UseTransactionManual),
    }
    settle(cx);
}

#[gpui::test]
fn off_shows_nothing_new_until_a_mode_or_a_typed_begin(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "update users set id = 1", cx);
    assert!(!shown("transaction-mode", cx));
    assert!(!shown("transaction-open", cx));

    run_script(&workspace, "begin", cx);
    assert!(shown("transaction-mode", cx));
    assert!(shown("transaction-open", cx));
}

#[gpui::test]
fn smart_waits_for_the_toolbar_to_commit_or_roll_back(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    choose(TransactionMode::Smart, cx);
    assert!(shown("transaction-mode", cx));

    for button in ["transaction-commit", "transaction-rollback"] {
        run_script(&workspace, "select 1", cx);
        assert!(!shown("transaction-open", cx));
        run_script(&workspace, "update users set id = 1", cx);
        click(button, cx);
        assert!(!shown("transaction-open", cx), "{button}");
    }

    assert_eq!(ended(&sent).len(), 2);
    assert!(!dialog_open(cx));
    let overrides = commands(&sent).into_iter().filter(|command| {
        matches!(
            command,
            Command::SetTransactionMode {
                mode: Some(TransactionMode::Smart),
                ..
            }
        )
    });
    assert_eq!(overrides.count(), 1);
}

#[gpui::test]
fn an_aborted_transaction_offers_only_roll_back(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "begin;\nfail here", cx);
    assert!(shown("transaction-aborted", cx));
    assert!(!shown("transaction-commit", cx));

    press("ctrl-w", cx);
    assert!(shown("leave-dialog", cx));
    assert!(!shown("leave-commit", cx));
    press("escape", cx);

    click("transaction-rollback", cx);
    assert!(!shown("transaction-aborted", cx));
}

#[gpui::test]
fn the_age_moves_on_and_takes_the_warning_color(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "begin", cx);
    let wait = |minutes: u64, cx: &mut VisualTestContext| {
        for _ in 0..minutes {
            cx.executor().advance_clock(Duration::from_secs(60));
            cx.run_until_parked();
        }
    };

    wait(9, cx);
    assert!(!shown("transaction-overdue", cx));
    wait(1, cx);
    assert!(shown("transaction-overdue", cx));

    workspace.update(cx, |workspace, cx| {
        workspace.state().clone().update(cx, |state, cx| {
            state.limits.set(LimitKey::TransactionReminderMinutes, 0);
            cx.notify();
        });
    });
    settle(cx);
    assert!(shown("transaction-open", cx), "0 is never");
}

/// A core that does not answer `EndTransaction` until it is cancelled.
async fn serve_holding(mut core: FakeCore, link: CoreLink, sent: Sent, held: Arc<Mutex<u32>>) {
    for event in core.initial_events() {
        if link.events.send(event).await.is_err() {
            return;
        }
    }
    let mut waiting = None;
    while let Ok(command) = link.commands.recv().await {
        if let Ok(mut sent) = sent.lock() {
            sent.push(command.clone());
        }
        let events = match command {
            Command::EndTransaction { request, .. } => {
                waiting = Some(request);
                if let Ok(mut held) = held.lock() {
                    *held += 1;
                }
                Vec::new()
            }
            Command::Cancel { request, .. } if waiting == Some(request) => {
                let error = ErrorInfo {
                    kind: ErrorKind::CommitCancelled,
                    message: "the commit was cancelled; nothing was saved".into(),
                    database: None,
                    identity: None,
                };
                vec![Event::RequestFailed { request, error }]
            }
            command => core.handle(command),
        };
        for event in events {
            if link.events.send(event).await.is_err() {
                return;
            }
        }
    }
}

fn holding(cx: &mut TestAppContext) -> (Entity<Workspace>, Sent, &mut VisualTestContext) {
    let (ui_link, core_link) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
    let sent = Sent::default();
    let serve = serve_holding(FakeCore::new(), core_link, sent.clone(), Default::default());
    cx.executor().spawn(serve).detach();
    let (workspace, cx) = launch_over(ui_link, cx);
    run_script(&workspace, "begin;\nupdate users set id = 1", cx);
    (workspace, sent, cx)
}

fn cancels(sent: &Sent) -> usize {
    let cancels = commands(sent)
        .into_iter()
        .filter(|command| matches!(command, Command::Cancel { .. }));
    cancels.count()
}

#[gpui::test]
fn a_commit_shows_progress_and_can_be_cancelled(cx: &mut TestAppContext) {
    let (_, sent, cx) = holding(cx);
    for cancel in ["click", "escape"] {
        click("transaction-commit", cx);
        assert!(shown("transaction-ending", cx));
        assert!(!shown("transaction-commit", cx));

        match cancel {
            "click" => click("transaction-cancel", cx),
            key => press(key, cx),
        }

        assert!(!shown("transaction-ending", cx), "{cancel}");
        assert!(shown("transaction-open", cx), "{cancel}");
    }
    assert_eq!(cancels(&sent), 2);
}

#[gpui::test]
fn the_close_dialog_waits_and_cancelling_keeps_the_tab(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = holding(cx);
    for cancel in ["leave-cancel", "escape"] {
        press("ctrl-w", cx);
        click("leave-commit", cx);
        assert!(shown("leave-dialog", cx), "it stays while committing");
        press("enter", cx);
        assert!(shown("leave-dialog", cx));

        match cancel {
            "escape" => press(cancel, cx),
            button => click(button, cx),
        }

        assert!(!shown("leave-dialog", cx), "{cancel}");
    }
    assert_eq!(cancels(&sent), 2);
    assert_eq!(crate::tests::tab_count(&workspace, cx), 1);
}

fn on_mysql(
    core: FakeCore,
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Sent, &mut VisualTestContext) {
    let (workspace, sent, cx) = launch_on(core, cx);
    active_editor(&workspace, cx).update(cx, |_, cx| {
        cx.emit(EditorPanelEvent::ConnectionPicked(MYSQL));
    });
    settle(cx);
    choose(TransactionMode::Smart, cx);
    run_script(&workspace, "update t; update t; update t", cx);
    (workspace, sent, cx)
}

fn allowed_then_executed(sent: &Sent) -> Vec<String> {
    let relevant = commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::AllowImplicitCommit { statements, .. } => Some(format!("allow {statements}")),
            Command::Execute {
                script, confirmed, ..
            } => Some(format!("{script} {confirmed}")),
            _ => None,
        });
    relevant.skip(1).collect()
}

#[gpui::test]
fn mysql_asks_before_saving_by_itself_and_runs_the_same_text(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = on_mysql(FakeCore::new(), cx);

    run_script(&workspace, "drop table t", cx);
    assert!(shown("implicit-commit", cx));
    press("enter", cx);
    assert!(!dialog_open(cx));
    assert!(shown("transaction-open", cx), "nothing was saved");

    run_script(&workspace, "drop table t", cx);
    click("implicit-run", cx);

    assert!(!shown("transaction-open", cx));
    let sent = allowed_then_executed(&sent);
    assert_eq!(
        sent,
        [
            "drop table t false",
            "drop table t false",
            "allow 3",
            "drop table t false"
        ]
    );
}

#[gpui::test]
fn a_confirming_connection_asks_once_about_both(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = on_mysql(FakeCore::new(), cx);
    let dialog = open_dialog(&workspace, Some(MYSQL), cx);
    dialog.update(cx, |dialog, cx| dialog.set_confirm_writes(true, cx));
    click("save-connection", cx);
    assert!(!dialog_open(cx));

    run_script(&workspace, "drop table t", cx);
    assert!(shown("confirm-write", cx));
    assert!(shown("also-saves", cx));
    click("write-run", cx);

    assert!(!dialog_open(cx));
    assert!(!shown("transaction-open", cx));
    let sent = allowed_then_executed(&sent);
    assert_eq!(sent, ["allow 3", "drop table t true"]);
}

#[gpui::test]
fn lost_changes_stay_until_seen(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    let tab = active_editor(&workspace, cx).read_with(cx, |editor, _| editor.tab());
    workspace.update_in(cx, |workspace, window, cx| {
        let lost = Event::ChangesLost { tab, statements: 0 };
        workspace.apply_events(vec![lost], window, cx);
    });
    settle(cx);

    assert!(shown("transaction-notice", cx));
    press("enter", cx);
    assert!(shown("transaction-notice", cx));
    press("escape", cx);
    assert!(!dialog_open(cx));
}

#[gpui::test]
fn the_search_box_offers_commit_and_roll_back_only_when_they_apply(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    let enabled = |workspace: &Entity<Workspace>, id, cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| workspace.is_available(id, cx))
    };
    assert!(!enabled(&workspace, ActionId::Commit, cx));
    run_script(&workspace, "begin", cx);
    assert!(enabled(&workspace, ActionId::Commit, cx));
    assert!(enabled(&workspace, ActionId::Rollback, cx));
}

#[gpui::test]
fn the_dialog_saves_the_mode_of_a_connection(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    open_dialog(&workspace, Some(ConnectionId(1)), cx);
    click("tab-environment-settings", cx);
    click("transaction-mode-manual", cx);
    click("save-connection", cx);

    let saved = commands(&sent)
        .into_iter()
        .find_map(|command| match command {
            Command::SaveConnection { settings, .. } => Some(settings.transaction_mode),
            _ => None,
        });
    assert_eq!(saved, Some(TransactionMode::Manual));
    assert!(
        shown("transaction-mode", cx),
        "the tab follows its connection"
    );
}
