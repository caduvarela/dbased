//! Interaction tests for CSV export (docs/PROJECT.md 3.3, 7.1, layer 2) over `FakeCore`,
//! which never writes a file.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{path::PathBuf, time::Duration};

use dbased_commands::{ConnectionId, Event, RequestId};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use gpui_component::WindowExt as _;

use crate::{
    export_dialog::{self, ExportDialog},
    registry::ActionId,
    results_panel::ResultPanel,
    state::{Delimiter, ExportJob, ExportPhase, ResultOrigin},
    tests::launch,
    workspace::Workspace,
};

// @NOTE: under a directory that does not exist, so no run finds a file to replace.
const TARGET: &str = "/nonexistent-dbased-test/orders.csv";

fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

fn run_script(workspace: &Entity<Workspace>, script: &str, cx: &mut VisualTestContext) {
    let editor = workspace
        .read_with(cx, |workspace, cx| workspace.active_editor(cx))
        .expect("an editor");
    editor.update_in(cx, |editor, window, cx| {
        editor.set_text(script, window, cx);
        editor.focus(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-enter");
    settle(cx);
}

fn first_result(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<ResultPanel> {
    workspace
        .read_with(cx, |workspace, cx| {
            let tab = workspace.state().read(cx).tabs.active()?;
            workspace.result_panel(*tab.results.first()?, cx)
        })
        .expect("a result panel")
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    settle(cx);
}

fn dialog_open(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

fn open_from_toolbar(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<ExportDialog> {
    click("export-csv", cx);
    assert!(dialog_open(cx), "the export dialog opens");
    first_result(workspace, cx)
        .read_with(cx, |panel, _| panel.export_dialog())
        .expect("an export dialog")
}

/// Opens the dialog for a statement of the test's choosing, on the connected Postgres.
fn open_for(
    workspace: &Entity<Workspace>,
    sql: &str,
    cx: &mut VisualTestContext,
) -> Entity<ExportDialog> {
    run_script(workspace, "select 1", cx);
    let panel = first_result(workspace, cx);
    let origin = ResultOrigin {
        connection: ConnectionId(1),
        sql: sql.to_string(),
    };
    let (state, sink) = panel.read_with(cx, |panel, _| panel.export_context());
    let dialog = cx.update(|window, cx| export_dialog::open(state, sink, origin, window, cx));
    settle(cx);
    dialog
}

fn type_path(dialog: &Entity<ExportDialog>, path: &str, cx: &mut VisualTestContext) {
    let input = dialog.read_with(cx, |dialog, _| dialog.path_input().clone());
    let path = path.to_string();
    input.update_in(cx, |input, window, cx| input.set_value(path, window, cx));
    cx.run_until_parked();
}

fn jobs(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<ExportJob> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).exports.jobs().to_vec()
    })
}

fn apply(workspace: &Entity<Workspace>, event: Event, cx: &mut VisualTestContext) {
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.apply_events(vec![event], window, cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn the_toolbar_button_exports_a_read_without_confirmation(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 3", cx);
    let dialog = open_from_toolbar(&workspace, cx);
    type_path(&dialog, TARGET, cx);
    dialog.update(cx, |dialog, cx| {
        dialog.set_delimiter(Delimiter::Semicolon, cx);
        dialog.set_bom(true, cx);
    });
    cx.run_until_parked();
    click("start-export", cx);

    assert!(!dialog_open(cx));
    let jobs = jobs(&workspace, cx);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].phase, ExportPhase::Completed);
    assert_eq!(jobs[0].path, PathBuf::from(TARGET));
    assert_eq!(jobs[0].rows_written, 3);

    click("dismiss-export", cx);
    assert!(self::jobs(&workspace, cx).is_empty());
}

#[gpui::test]
fn enter_in_the_dialog_starts_the_export(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 3", cx);
    let dialog = open_from_toolbar(&workspace, cx);
    type_path(&dialog, TARGET, cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(!dialog_open(cx));
    assert_eq!(jobs(&workspace, cx).len(), 1);
}

#[gpui::test]
fn a_relative_path_keeps_the_dialog_open(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 3", cx);
    let dialog = open_from_toolbar(&workspace, cx);
    type_path(&dialog, "orders.csv", cx);
    click("start-export", cx);
    assert!(dialog_open(cx));
    let error = dialog.read_with(cx, |dialog, _| dialog.error().map(str::to_string));
    assert_eq!(error.as_deref(), Some("Enter an absolute path."));
    assert!(jobs(&workspace, cx).is_empty());
}

#[gpui::test]
fn browse_fills_the_path_from_the_native_prompt(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 3", cx);
    let dialog = open_from_toolbar(&workspace, cx);
    type_path(&dialog, TARGET, cx);
    click("browse-export", cx);
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|directory| Some(directory.join("picked.csv")));
    settle(cx);
    let input = dialog.read_with(cx, |dialog, _| dialog.path_input().clone());
    let value = input.read_with(cx, |input, _| input.value().to_string());
    assert_eq!(value, "/nonexistent-dbased-test/picked.csv");
}

#[gpui::test]
fn an_existing_file_needs_confirmation(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 3", cx);
    let dialog = open_from_toolbar(&workspace, cx);
    let existing = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    type_path(&dialog, existing, cx);
    click("start-export", cx);
    assert!(dialog_open(cx));
    assert_eq!(dialog.read_with(cx, |dialog, _| dialog.risks().len()), 1);
    assert!(jobs(&workspace, cx).is_empty());
}

#[gpui::test]
fn a_statement_that_may_write_needs_its_own_confirmation(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_for(&workspace, "sleep", cx);
    type_path(&dialog, TARGET, cx);
    click("start-export", cx);
    assert_eq!(dialog.read_with(cx, |dialog, _| dialog.risks().len()), 1);

    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(dialog_open(cx), "Enter does not accept the risk");
    assert!(jobs(&workspace, cx).is_empty());

    click("confirm-export", cx);
    assert!(!dialog_open(cx));
    assert_eq!(jobs(&workspace, cx)[0].phase, ExportPhase::Running);
}

#[gpui::test]
fn progress_is_shown_and_cancel_ends_the_export(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_for(&workspace, "sleep", cx);
    type_path(&dialog, TARGET, cx);
    click("start-export", cx);
    click("confirm-export", cx);
    let request: RequestId = jobs(&workspace, cx)[0].request;

    apply(
        &workspace,
        Event::ExportProgress {
            request,
            rows_written: 1_500,
            bytes_written: 4_096,
        },
        cx,
    );
    assert_eq!(
        jobs(&workspace, cx)[0].message(),
        format!("Exporting to {TARGET}: 1,500 rows, 4.0 KiB")
    );

    click("cancel-export", cx);
    assert_eq!(jobs(&workspace, cx)[0].phase, ExportPhase::Cancelled);
    assert!(cx.debug_bounds("dismiss-export").is_some());
}

#[gpui::test]
fn a_failed_export_says_why(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_for(&workspace, "fail now", cx);
    type_path(&dialog, TARGET, cx);
    click("start-export", cx);
    click("confirm-export", cx);
    assert_eq!(
        jobs(&workspace, cx)[0].phase,
        ExportPhase::Failed("syntax error".to_string())
    );
}

#[gpui::test]
fn the_palette_exports_the_result_on_screen(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 3", cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    let palette = workspace
        .read_with(cx, |workspace, _| workspace.command_palette())
        .expect("a palette");
    assert!(palette.read_with(cx, |palette, _| palette.is_enabled(ActionId::ExportCsv)));
    cx.simulate_input("export");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(dialog_open(cx));
    let opened = workspace.read_with(cx, |workspace, cx| {
        let tab = workspace.state().read(cx).tabs.active()?;
        let panel = workspace.result_panel(*tab.results.first()?, cx)?;
        panel.read(cx).export_dialog()
    });
    assert!(opened.is_some());
}

#[gpui::test]
fn export_is_unavailable_without_rows(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "fail now", cx);
    assert!(cx.debug_bounds("export-csv").is_none());
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    let palette = workspace
        .read_with(cx, |workspace, _| workspace.command_palette())
        .expect("a palette");
    assert!(!palette.read_with(cx, |palette, _| palette.is_enabled(ActionId::ExportCsv)));
}
