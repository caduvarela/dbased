//! The confirmation before a possible write (docs/PROJECT.md 16.3, 16.4).

use dbased_commands::{Command, ConnectionId, fake::FakeCore};
use gpui::{Entity, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};

use super::{
    Sent, active_editor, browse_ids, click, commands, dialog_open, launch_on, open_public,
    open_with_enter, panel, run_script, settle,
};
use crate::{export_dialog, state::ResultOrigin, workspace::Workspace};

/// Each `Execute` sent: its script and whether it was confirmed.
fn executed(sent: &Sent) -> Vec<(String, bool)> {
    let executes = commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Execute {
                script, confirmed, ..
            } => Some((script, confirmed)),
            _ => None,
        });
    executes.collect()
}

/// Presses and releases each key: a button answers on the release, which
/// `simulate_keystrokes` does not send.
fn keys(keystrokes: &'static str, cx: &mut VisualTestContext) {
    for typed in keystrokes.split(' ') {
        let keystroke = Keystroke::parse(typed).unwrap_or_else(|error| panic!("{error}"));
        cx.simulate_keystrokes(typed);
        cx.simulate_event(KeyUpEvent { keystroke });
        settle(cx);
    }
}

fn result_count(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    workspace.read_with(cx, |workspace, cx| {
        let tab = workspace.state().read(cx).tabs.active();
        tab.map_or(0, |tab| tab.results.len())
    })
}

fn on_production(cx: &mut TestAppContext) -> (Entity<Workspace>, Sent, &mut VisualTestContext) {
    launch_on(FakeCore::with_production(), cx)
}

#[gpui::test]
fn a_read_and_plain_transaction_control_run_at_once(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = on_production(cx);

    run_script(&workspace, "begin;\nselect 1;\ncommit", cx);

    assert!(!dialog_open(cx));
    assert_eq!(
        executed(&sent),
        [("begin;\nselect 1;\ncommit".to_string(), false)]
    );
}

#[gpui::test]
fn no_key_runs_a_write_from_the_dialog_as_it_opens(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = on_production(cx);
    run_script(&workspace, "select 3", cx);
    assert_eq!(result_count(&workspace, cx), 1);

    for dismiss in ["enter", "escape"] {
        run_script(&workspace, "delete from users", cx);
        assert!(dialog_open(cx));
        assert!(cx.debug_bounds("connection-heading").is_some());
        keys("ctrl-enter ctrl-shift-enter", cx);
        // Enter is on the focused Cancel button.
        keys(dismiss, cx);
        assert!(!dialog_open(cx), "{dismiss}");
    }

    assert_eq!(executed(&sent).len(), 1);
    assert_eq!(result_count(&workspace, cx), 1, "Cancel keeps the results");
    let editor = active_editor(&workspace, cx);
    assert!(editor.update_in(cx, |editor, window, cx| editor.is_focused(window, cx)));
}

#[gpui::test]
fn tab_and_space_run_it(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = on_production(cx);
    run_script(&workspace, "delete from users", cx);

    keys("tab space", cx);

    assert!(!dialog_open(cx));
    assert_eq!(executed(&sent), [("delete from users".to_string(), true)]);
}

#[gpui::test]
fn the_run_button_runs_what_was_shown_once(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = on_production(cx);
    run_script(
        &workspace,
        "begin;\ndelete from users;\ncommit;\nupdate users set id = 1",
        cx,
    );

    click("write-run", cx);

    assert!(!dialog_open(cx));
    assert_eq!(executed(&sent).len(), 1);
    assert!(executed(&sent)[0].1);
}

#[gpui::test]
fn running_the_current_statement_and_a_selection_ask_too(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = on_production(cx);
    let editor = active_editor(&workspace, cx);
    editor.update_in(cx, |editor, window, cx| {
        editor.set_text("delete from users", window, cx);
        editor.focus(window, cx);
    });
    cx.run_until_parked();

    for run in ["ctrl-enter", "ctrl-a ctrl-enter"] {
        keys(run, cx);
        assert!(dialog_open(cx), "{run}");
        keys("escape", cx);
    }

    assert!(executed(&sent).is_empty());
}

#[gpui::test]
fn a_connection_that_does_not_confirm_never_asks(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);

    run_script(&workspace, "delete from users", cx);

    assert!(!dialog_open(cx));
    assert_eq!(executed(&sent), [("delete from users".to_string(), false)]);
}

fn applied(sent: &Sent) -> Vec<bool> {
    let applies = commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::ApplyChanges { confirmed, .. } => Some(confirmed),
            _ => None,
        });
    applies.collect()
}

#[gpui::test]
fn applying_edits_asks_with_the_sql_and_enter_does_not_apply(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = on_production(cx);
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let users = panel(&workspace, browse, cx);
    let table = users.read_with(cx, |panel, _| panel.table().expect("a grid").clone());
    table.update(cx, |table, cx| table.set_selected_cell(0, 1, cx));
    users.update_in(cx, |panel, window, cx| panel.focus(window, cx));
    cx.run_until_parked();
    keys("f2", cx);
    cx.simulate_input("!");
    keys("enter", cx);

    for attempt in ["enter", "ctrl-enter", "escape"] {
        keys("ctrl-s", cx);
        assert!(dialog_open(cx), "{attempt}");
        assert!(cx.debug_bounds("preview-sql").is_some());
        keys(attempt, cx);
    }
    assert!(applied(&sent).is_empty());

    keys("ctrl-s", cx);
    click("preview-apply", cx);
    assert_eq!(applied(&sent), [true]);
}

fn exported(sent: &Sent) -> Vec<bool> {
    let exports = commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Export { confirmed, .. } => Some(confirmed),
            _ => None,
        });
    exports.collect()
}

#[gpui::test]
fn exporting_a_write_asks_once_and_starts_on_cancel(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = on_production(cx);
    run_script(&workspace, "select 1", cx);
    let result = workspace.read_with(cx, |workspace, cx| {
        let tab = workspace.state().read(cx).tabs.active()?;
        workspace.result_panel(*tab.results.first()?, cx)
    });
    let (state, sink) = result
        .expect("a result panel")
        .read_with(cx, |panel, _| panel.export_context());
    let origin = ResultOrigin {
        connection: ConnectionId(1),
        tab: None,
        sql: "delete from users returning *".to_string(),
        values: crate::state::RunValues::AS_WRITTEN,
    };
    let open = |cx: &mut VisualTestContext| {
        let (state, sink, origin) = (state.clone(), sink.clone(), origin.clone());
        cx.update(|window, cx| export_dialog::open(state, sink, origin, None, window, cx));
        settle(cx);
    };

    open(cx);
    keys("enter", cx);
    assert!(cx.debug_bounds("statement-text").is_some());
    // The focus is now on Cancel.
    keys("enter", cx);
    assert!(!dialog_open(cx));
    assert!(exported(&sent).is_empty());

    open(cx);
    click("start-export", cx);
    click("confirm-export", cx);
    assert_eq!(exported(&sent), [true]);
}

#[gpui::test]
fn enter_on_the_run_button_does_nothing(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = on_production(cx);
    run_script(&workspace, "delete from users", cx);

    keys("tab enter ctrl-enter", cx);

    assert!(dialog_open(cx));
    assert!(executed(&sent).is_empty());
}

#[gpui::test]
fn exporting_a_write_from_an_open_transaction_says_both_and_sends_the_tab(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = on_production(cx);
    run_script(&workspace, "begin;\nselect 1", cx);
    let result = workspace.read_with(cx, |workspace, cx| {
        let tab = workspace.state().read(cx).tabs.active()?;
        Some((tab.id, workspace.result_panel(*tab.results.first()?, cx)?))
    });
    let (tab, panel) = result.expect("a result panel");
    let (state, sink) = panel.read_with(cx, |panel, _| panel.export_context());
    let origin = ResultOrigin {
        connection: ConnectionId(1),
        tab: Some(tab),
        sql: "delete from users returning *".to_string(),
        values: crate::state::RunValues::AS_WRITTEN,
    };

    let dialog = cx.update(|window, cx| export_dialog::open(state, sink, origin, None, window, cx));
    settle(cx);
    click("start-export", cx);

    let risks = dialog.read_with(cx, |dialog, _| dialog.risks().to_vec());
    assert_eq!(
        risks,
        [
            crate::i18n::text("export.open_transaction"),
            crate::i18n::text("export.not_read_only"),
        ]
    );
    assert!(cx.debug_bounds("statement-text").is_some());

    click("confirm-export", cx);
    let tabs: Vec<_> = commands(&sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Export { tab, confirmed, .. } => Some((tab, confirmed)),
            _ => None,
        })
        .collect();
    assert_eq!(tabs, [(Some(tab), true)]);
}

#[gpui::test]
fn the_export_question_starts_with_the_whole_statement_open(cx: &mut TestAppContext) {
    let (workspace, _, cx) = on_production(cx);
    run_script(&workspace, "select 1", cx);
    let result = workspace.read_with(cx, |workspace, cx| {
        let tab = workspace.state().read(cx).tabs.active()?;
        workspace.result_panel(*tab.results.first()?, cx)
    });
    let (state, sink) = result
        .expect("a result panel")
        .read_with(cx, |panel, _| panel.export_context());
    let origin = ResultOrigin {
        connection: ConnectionId(1),
        tab: None,
        sql: format!("delete from users where id in ({})", "1,\n".repeat(200)),
        values: crate::state::RunValues::AS_WRITTEN,
    };
    cx.update(|window, cx| export_dialog::open(state, sink, origin, None, window, cx));
    settle(cx);

    assert!(cx.debug_bounds("statement-row-5").is_some());
    assert!(cx.debug_bounds("show-statement").is_none());
}
