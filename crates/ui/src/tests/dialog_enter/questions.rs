//! The questions before a write or before leaving a transaction, and the SQL preview.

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
