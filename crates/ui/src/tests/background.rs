//! The list of what runs in the background (docs/PROJECT.md 33.4) over `FakeCore`, whose
//! `sleep` runs until it is cancelled. Time is the test's clock.

use std::time::Duration;

use dbased_commands::Command;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::export::{TARGET, apply, jobs, open_for, type_path};
use super::portions::launch_portioned;
use super::{Sent, active_editor, click, commands, launch, launch_on, run_script, settle};
use crate::{
    state::{ExportPhase, background::TaskPhase},
    workspace::Workspace,
};

pub(super) fn pass(seconds: u64, cx: &mut VisualTestContext) {
    for _ in 0..seconds {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

pub(super) fn shown(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

/// The duration the first line shows, under a minute.
fn seconds_shown(cx: &mut VisualTestContext) -> Option<u32> {
    (0..60).find(|seconds| {
        // @NOTE: the lookup takes only static names, and a test can afford the leak.
        let selector: &'static str = format!("background-time:0:{seconds:02}").leak();
        cx.debug_bounds(selector).is_some()
    })
}

pub(super) fn open_list(cx: &mut VisualTestContext) {
    click("background-text", cx);
    assert!(shown("background-list", cx), "the list opens");
}

/// What the status bar says now, or `None` when the text is not there.
fn said(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let now = cx.background_executor().now();
        let delay = state.background_rules().delay;
        state
            .background
            .summary(now, delay)
            .map(|summary| summary.text())
    })
}

/// A run that never ends by itself, left behind on its tab.
pub(super) fn leave_a_run(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    run_script(workspace, "sleep", cx);
    cx.simulate_keystrokes("ctrl-t");
    settle(cx);
}

pub(super) fn cancels(sent: &Sent) -> usize {
    commands(sent)
        .iter()
        .filter(|command| matches!(command, Command::Cancel { .. }))
        .count()
}

fn phases(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<TaskPhase> {
    workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let now = cx.background_executor().now();
        let delay = state.background_rules().delay;
        let tasks = state.background.listed(now, delay);
        tasks.iter().map(|task| task.phase.clone()).collect()
    })
}

#[gpui::test]
fn a_run_counts_only_after_its_tab_is_left_and_stops_on_return(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "sleep", cx);
    pass(10, cx);
    assert_eq!(said(&workspace, cx), None, "the tab on screen says it");

    cx.simulate_keystrokes("ctrl-t");
    settle(cx);
    assert_eq!(said(&workspace, cx).as_deref(), Some("1 in the background"));
    assert!(shown("background-text:1 in the background", cx));

    cx.simulate_keystrokes("ctrl-shift-tab");
    settle(cx);
    assert_eq!(said(&workspace, cx), None);
    assert!(!shown("background-text", cx));
}

#[gpui::test]
fn a_run_of_a_second_never_shows(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "sleep", cx);
    cx.simulate_keystrokes("ctrl-t");
    cx.run_until_parked();
    assert_eq!(said(&workspace, cx), None);
    assert!(!shown("background-text", cx));
}

#[gpui::test]
fn the_text_appears_when_the_work_is_old_enough(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "sleep", cx);
    cx.simulate_keystrokes("ctrl-t");
    cx.run_until_parked();
    pass(3, cx);
    assert!(shown("background-text", cx));
}

#[gpui::test]
fn the_window_stays_still_while_the_list_is_closed(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    leave_a_run(&workspace, cx);
    // @NOTE: long enough for the caret of the editor to stop blinking.
    pass(15, cx);
    let draws = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            (workspace.draws(), workspace.bar_draws(cx))
        })
    };
    let before = draws(cx);
    pass(10, cx);
    assert_eq!(draws(cx), before);
}

#[gpui::test]
fn the_open_list_counts_the_seconds(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    leave_a_run(&workspace, cx);
    pass(3, cx);
    open_list(cx);
    assert!(shown(
        "background-line:Query · Local Postgres · Query 1",
        cx
    ));

    pass(15, cx);

    let list = workspace
        .read_with(cx, |workspace, _| workspace.background_list())
        .expect("a list");
    let before = list.read_with(cx, |list, _| list.draws());
    pass(3, cx);
    let after = list.read_with(cx, |list, _| list.draws());
    assert_eq!(after - before, 3);
    let counted = seconds_shown(cx).expect("a duration");
    pass(3, cx);
    assert_eq!(seconds_shown(cx), Some(counted + 3));
}

#[gpui::test]
fn cancel_from_the_list_ends_as_cancel_from_the_tab(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(Default::default(), cx);
    leave_a_run(&workspace, cx);
    pass(3, cx);
    open_list(cx);
    click("background-cancel", cx);

    assert_eq!(cancels(&sent), 1);
    assert_eq!(phases(&workspace, cx), [TaskPhase::Cancelled]);
    cx.simulate_keystrokes("escape");
    settle(cx);
    cx.simulate_keystrokes("ctrl-shift-tab");
    settle(cx);
    let editor = active_editor(&workspace, cx);
    let tab = editor.read_with(cx, |editor, _| editor.tab());
    let from_list = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let tab = state
            .tabs
            .get(tab)
            .map(|tab| (tab.activity, tab.last_run.clone()));
        tab.expect("the tab")
    });

    run_script(&workspace, "sleep", cx);
    cx.dispatch_action(crate::actions::CancelExecution);
    settle(cx);
    let from_tab = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let tab = state
            .tabs
            .get(tab)
            .map(|tab| (tab.activity, tab.last_run.clone()));
        tab.expect("the tab")
    });
    assert_eq!(from_list, from_tab);
}

#[gpui::test]
fn a_click_on_a_line_goes_to_its_tab(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    leave_a_run(&workspace, cx);
    pass(3, cx);
    open_list(cx);
    click("background-line:Query · Local Postgres · Query 1", cx);

    assert!(!shown("background-list", cx));
    assert_eq!(said(&workspace, cx), None, "the run is on screen again");
}

#[gpui::test]
fn the_list_works_from_the_keyboard_and_gives_the_focus_back(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(Default::default(), cx);
    leave_a_run(&workspace, cx);
    pass(3, cx);
    let typed_in = active_editor(&workspace, cx);

    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.simulate_input("background tasks");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(shown("background-list", cx), "the palette opens it");

    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!shown("background-list", cx));
    let focused = cx.update(|window, cx| typed_in.read(cx).is_focused(window, cx));
    assert!(focused, "the focus is back in the editor");

    open_list(cx);
    cx.simulate_keystrokes("down up delete");
    settle(cx);
    assert_eq!(cancels(&sent), 1);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(!shown("background-list", cx));
    let tab = active_editor(&workspace, cx).read_with(cx, |editor, _| editor.tab());
    let left = typed_in.read_with(cx, |editor, _| editor.tab());
    assert_ne!(tab, left, "Enter goes to the tab of the line");
}

#[gpui::test]
fn two_exports_one_failing_are_said_until_the_list_is_opened(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    for statement in ["select 3", "fail now"] {
        let dialog = open_for(&workspace, statement, cx);
        type_path(&dialog, TARGET, cx);
        click("start-export", cx);
        if shown("confirm-export", cx) {
            click("confirm-export", cx);
        }
    }
    assert_eq!(jobs(&workspace, cx).len(), 2);
    assert_eq!(said(&workspace, cx).as_deref(), Some("1 failed"));

    open_list(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(said(&workspace, cx), None);
    assert!(!shown("background-text", cx));
}

#[gpui::test]
fn clear_forgets_the_finished_exports(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_for(&workspace, "select 3", cx);
    type_path(&dialog, TARGET, cx);
    click("start-export", cx);
    assert_eq!(said(&workspace, cx).as_deref(), Some("Export finished"));

    open_list(cx);
    assert!(shown("background-open-folder", cx));
    click("background-clear", cx);
    assert!(jobs(&workspace, cx).is_empty());
    assert!(shown("background-empty", cx));
}

#[gpui::test]
fn a_running_export_is_listed_and_can_be_cancelled(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_for(&workspace, "sleep", cx);
    type_path(&dialog, TARGET, cx);
    click("start-export", cx);
    click("confirm-export", cx);
    pass(2, cx);
    open_list(cx);
    click("background-cancel", cx);

    assert_eq!(jobs(&workspace, cx)[0].phase, ExportPhase::Cancelled);
    assert_eq!(phases(&workspace, cx)[0], TaskPhase::Cancelled);
    assert!(!shown("background-cancel", cx));
}

#[gpui::test]
fn the_list_never_shows_the_statement(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    leave_a_run(&workspace, cx);
    pass(3, cx);
    let titles = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let now = cx.background_executor().now();
        let delay = state.background_rules().delay;
        let tasks = state.background.listed(now, delay);
        tasks.iter().map(|task| task.at.clone()).collect::<Vec<_>>()
    });
    assert_eq!(titles, ["Local Postgres · Query 1"]);
}

#[gpui::test]
fn what_an_export_left_out_is_said_in_the_list(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_for(&workspace, "sleep", cx);
    type_path(&dialog, TARGET, cx);
    click("start-export", cx);
    click("confirm-export", cx);
    let request = jobs(&workspace, cx)[0].request;
    apply(
        &workspace,
        dbased_commands::Event::ExportFinished {
            request,
            status: dbased_commands::ExportStatus::Completed,
            rows_written: 3,
            bytes_written: 48,
            notes: vec![dbased_commands::ExportNote::ValuesCut(1)],
        },
        cx,
    );
    assert!(!shown("export-note", cx), "the list is closed");
    open_list(cx);
    assert!(shown("export-note", cx));
}

#[gpui::test]
fn a_row_count_counts_on_screen_too_and_can_be_cancelled(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 4312 slow", cx);
    click("count-rows", cx);
    pass(2, cx);
    assert_eq!(said(&workspace, cx).as_deref(), Some("1 in the background"));

    open_list(cx);
    assert!(shown(
        "background-line:Row count · Local Postgres · Query 1",
        cx
    ));
    click("background-cancel", cx);

    assert_eq!(phases(&workspace, cx), [TaskPhase::Cancelled]);
    let cancelled = commands(&sent)
        .iter()
        .any(|command| matches!(command, Command::CancelCount { .. }));
    assert!(cancelled);
}

#[gpui::test]
fn load_all_is_listed_and_a_page_is_not(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 9000 slow", cx);

    click("load-more", cx);
    pass(3, cx);
    assert_eq!(said(&workspace, cx), None, "one page is not a task");
    cx.dispatch_action(crate::actions::CancelExecution);
    settle(cx);
    run_script(&workspace, "select 9000 slow", cx);

    click("load-all", cx);
    pass(3, cx);
    assert_eq!(said(&workspace, cx).as_deref(), Some("1 in the background"));
    open_list(cx);
    assert!(shown(
        "background-line:Load all · Local Postgres · Query 1",
        cx
    ));
    click("background-cancel", cx);

    assert_eq!(phases(&workspace, cx), [TaskPhase::Cancelled]);
    assert_eq!(cancels(&sent), 2);
}
