//! The questions before a write or before leaving a transaction, and the SQL preview.

use dbased_commands::{TlsMode, fake::NO_TLS_HOST};

use crate::connection_dialog::Field;

use super::*;

fn writing(cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::with_production(), cx);
    run_script(&workspace, "delete from users", cx);
    (workspace, sent, cx)
}

fn leaving(cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "begin;\nupdate users set id = 1", cx);
    press_key("ctrl-w", cx);
    (workspace, sent, cx)
}

fn implicit_commit(cx: &mut TestAppContext) -> Launched<'_> {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    active_editor(&workspace, cx).update(cx, |_, cx| {
        cx.emit(crate::editor_panel::EditorPanelEvent::ConnectionPicked(
            ConnectionId(2),
        ));
    });
    settle(cx);
    cx.dispatch_action(crate::actions::UseTransactionSmart);
    settle(cx);
    run_script(&workspace, "update t; update t; update t", cx);
    run_script(&workspace, "drop table t", cx);
    (workspace, sent, cx)
}

fn preview(cx: &mut TestAppContext, core: FakeCore) -> Launched<'_> {
    let (launched, users) = staged(cx, core);
    let (workspace, sent, cx) = launched;
    users.update_in(cx, |panel, window, cx| panel.preview_changes(window, cx));
    settle(cx);
    (workspace, sent, cx)
}

fn confirmed_preview(cx: &mut TestAppContext) -> Launched<'_> {
    preview(cx, FakeCore::with_production())
}

fn plain_preview(cx: &mut TestAppContext) -> Launched<'_> {
    preview(cx, FakeCore::new())
}

#[gpui::test]
fn the_write_question_runs_from_no_enter(cx: &mut TestAppContext) {
    for button in ["write-cancel", "close"] {
        backs_out(button, "Execute", writing(&mut cx.new_app()));
    }
    does_nothing("write-run", writing(&mut cx.new_app()));
}

#[gpui::test]
fn a_transaction_is_ended_by_no_enter(cx: &mut TestAppContext) {
    for button in ["leave-cancel", "close"] {
        backs_out(button, "EndTransaction", leaving(&mut cx.new_app()));
    }
    for button in ["leave-commit", "leave-rollback"] {
        does_nothing(button, leaving(&mut cx.new_app()));
    }
}

#[gpui::test]
fn an_implicit_commit_runs_from_no_enter(cx: &mut TestAppContext) {
    for button in ["implicit-cancel", "close"] {
        backs_out(button, "Execute", implicit_commit(&mut cx.new_app()));
    }
    does_nothing("implicit-run", implicit_commit(&mut cx.new_app()));
}

#[gpui::test]
fn the_preview_that_confirms_applies_from_no_enter(cx: &mut TestAppContext) {
    for button in ["preview-close", "close"] {
        backs_out(button, "ApplyChanges", confirmed_preview(&mut cx.new_app()));
    }
    does_nothing("preview-apply", confirmed_preview(&mut cx.new_app()));
}

#[gpui::test]
fn the_plain_preview_applies_only_from_apply(cx: &mut TestAppContext) {
    for button in ["preview-close", "close"] {
        backs_out(button, "ApplyChanges", plain_preview(&mut cx.new_app()));
    }
    let (names, open) = fresh(plain_preview(&mut cx.new_app()));
    assert_eq!((names, open), (Vec::new(), false));
    does_nothing("preview-copy", plain_preview(&mut cx.new_app()));
    answers(
        "preview-apply",
        "ApplyChanges",
        plain_preview(&mut cx.new_app()),
    );
}

#[gpui::test]
fn the_preview_closed_by_its_button_opens_again(cx: &mut TestAppContext) {
    for core in [FakeCore::new(), FakeCore::with_production()] {
        let mut app = cx.new_app();
        let ((_workspace, _sent, cx), users) = staged(&mut app, core);
        for _ in 0..2 {
            users.update_in(cx, |panel, window, cx| panel.preview_changes(window, cx));
            settle(cx);
            assert!(dialog_open(cx));
            click("preview-close", cx);
            assert!(!dialog_open(cx));
        }
    }
}

#[gpui::test]
fn a_transaction_notice_closes_only_from_its_button(cx: &mut TestAppContext) {
    for (button, closed) in [
        (None, false),
        (Some("notice-ok"), true),
        (Some("close"), true),
    ] {
        let mut app = cx.new_app();
        let (workspace, sent, cx) = launch_on(FakeCore::new().with_failing_commit(), &mut app);
        run_script(&workspace, "begin;\nupdate users set id = 1", cx);
        press_key("ctrl-w", cx);
        click("leave-commit", cx);
        assert!(cx.debug_bounds("transaction-notice").is_some());
        if let Some(button) = button {
            tab_to(button, cx);
        }
        pressed("enter", &sent, cx);
        assert_eq!(!dialog_open(cx), closed, "{button:?}");
    }
}

/// Giving the encryption up, which stands for every question about security. Enter on
/// `button`, or where the focus is: whether the form then lets go of it.
fn weakened(button: Option<&str>, cx: &mut TestAppContext) -> bool {
    let (workspace, _sent, cx) = launch_on(FakeCore::new(), cx);
    let dialog = open_dialog(&workspace, Some(ConnectionId(1)), cx);
    set_text(&dialog, Field::Host, NO_TLS_HOST, cx);
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.set_tls(TlsMode::Require, cx);
        dialog.test(window, cx);
    });
    settle(cx);
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.confirm_retry(crate::state::Retry::Unencrypted, window, cx);
    });
    settle(cx);
    if let Some(button) = button {
        tab_to(button, cx);
    }
    press_key("enter", cx);
    assert!(cx.debug_bounds("accept-question").is_none(), "{button:?}");
    dialog.read_with(cx, |dialog, cx| dialog.collect(cx).tls) == TlsMode::Prefer
}

#[gpui::test]
fn a_security_question_accepts_only_from_its_button(cx: &mut TestAppContext) {
    for button in [None, Some("dismiss-question"), Some("close")] {
        assert!(!weakened(button, &mut cx.new_app()), "{button:?}");
    }
    assert!(weakened(Some("accept-question"), &mut cx.new_app()));
}

fn asking_values<'a>(cx: &'a mut TestAppContext, core: FakeCore, sql: &str) -> Launched<'a> {
    let (workspace, sent, cx) = launch_on(core, cx);
    run_script(&workspace, sql, cx);
    cx.simulate_input("7");
    cx.run_until_parked();
    (workspace, sent, cx)
}

#[gpui::test]
fn the_values_dialog_runs_from_a_field_or_from_run(cx: &mut TestAppContext) {
    let read = "select * from users where id = :id";
    for button in ["parameters-cancel", "close"] {
        let mut app = cx.new_app();
        let launched = asking_values(&mut app, FakeCore::new(), read);
        backs_out(button, "Execute", launched);
    }
    for button in ["parameters-run", "parameters-written"] {
        let mut app = cx.new_app();
        let launched = asking_values(&mut app, FakeCore::new(), read);
        answers(button, "Execute", launched);
    }
    let (names, _) = fresh(asking_values(&mut cx.new_app(), FakeCore::new(), read));
    assert!(sends(&names, "Execute"), "{names:?}");
}

#[gpui::test]
fn the_values_of_a_confirmed_write_run_from_no_enter(cx: &mut TestAppContext) {
    let write = "delete from users where id = :id";
    for button in ["parameters-cancel", "close"] {
        let mut app = cx.new_app();
        let launched = asking_values(&mut app, FakeCore::with_production(), write);
        backs_out(button, "Execute", launched);
    }
    for button in ["parameters-run", "parameters-written"] {
        let mut app = cx.new_app();
        let launched = asking_values(&mut app, FakeCore::with_production(), write);
        does_nothing(button, launched);
    }
}
