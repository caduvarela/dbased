//! The export dialog's formats, table name and statement (docs/PROJECT.md 25.3) over
//! `FakeCore`.

use std::{path::Path, time::Instant};

use dbased_commands::{
    Command, Event, ExportFormat, ExportNote, ExportStatus, RequestId, SettingValue, fake::FakeCore,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{
    Sent, click, commands, dialog_open,
    export::{TARGET, apply, jobs, open_for, open_from_toolbar, type_path},
    launch, launch_on, run_script, settle,
};
use crate::{
    export_dialog::ExportDialog,
    state::{ExportKind, ExportPhase},
    workspace::Workspace,
};

fn choose(dialog: &Entity<ExportDialog>, kind: ExportKind, cx: &mut VisualTestContext) {
    dialog.update_in(cx, |dialog, window, cx| dialog.set_kind(kind, window, cx));
    settle(cx);
}

fn path_of(dialog: &Entity<ExportDialog>, cx: &mut VisualTestContext) -> String {
    let input = dialog.read_with(cx, |dialog, _| dialog.path_input().clone());
    input.read_with(cx, |input, _| input.value().to_string())
}

fn table_of(dialog: &Entity<ExportDialog>, cx: &mut VisualTestContext) -> String {
    let input = dialog.read_with(cx, |dialog, _| dialog.table_input().clone());
    input.read_with(cx, |input, _| input.value().to_string())
}

fn type_table(dialog: &Entity<ExportDialog>, text: &str, cx: &mut VisualTestContext) {
    let input = dialog.read_with(cx, |dialog, _| dialog.table_input().clone());
    input.update_in(cx, |input, window, cx| input.focus(window, cx));
    cx.simulate_input(text);
    settle(cx);
}

fn exported_formats(sent: &Sent) -> Vec<ExportFormat> {
    commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Export { format, .. } => Some(format),
            _ => None,
        })
        .collect()
}

fn lookup_requests(sent: &Sent) -> Vec<RequestId> {
    commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::LoadSourceTable { request, .. } => Some(request),
            _ => None,
        })
        .collect()
}

fn launch_with_table<'a>(
    table: Option<&str>,
    cx: &'a mut TestAppContext,
) -> (Entity<Workspace>, Sent, &'a mut VisualTestContext) {
    let mut core = FakeCore::new();
    core.set_source_table(table.map(str::to_string));
    launch_on(core, cx)
}

#[gpui::test]
fn the_format_is_sent_and_remembered(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_with_table(None, cx);
    run_script(&workspace, "select 3", cx);
    let columns = workspace.read_with(cx, |workspace, cx| {
        let state = workspace.state().read(cx);
        let result = state.tabs.active().and_then(|tab| tab.results.first());
        result
            .and_then(|result| state.result(*result))
            .map(|result| result.columns.len() as u32)
    });
    let dialog = open_from_toolbar(&workspace, cx);
    click("format-excel", cx);
    assert!(path_of(&dialog, cx).ends_with("export.xlsx"));
    type_path(&dialog, "//nonexistent-dbased-test/share/a.xlsx", cx);
    click("start-export", cx);

    assert_eq!(
        exported_formats(&sent),
        [ExportFormat::Excel {
            header: true,
            columns
        }]
    );
    let saved = commands(&sent).into_iter().any(|command| {
        matches!(command, Command::SaveSetting { key, value, .. }
            if key == "export_format" && value == SettingValue::Text("excel".to_string()))
    });
    assert!(saved);

    let dialog = open_from_toolbar(&workspace, cx);
    assert!(path_of(&dialog, cx).ends_with("export.xlsx"));
}

#[gpui::test]
fn a_new_format_renames_the_file_and_asks_about_it_again(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 3", cx);
    let dialog = open_from_toolbar(&workspace, cx);
    type_path(&dialog, TARGET, cx);
    click("browse-export", cx);
    cx.simulate_new_path_selection(|directory| Some(directory.join("picked.csv")));
    settle(cx);
    choose(&dialog, ExportKind::Json, cx);
    assert_eq!(
        Path::new(&path_of(&dialog, cx)).file_name(),
        Some("picked.json".as_ref())
    );

    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    type_path(&dialog, manifest, cx);
    choose(&dialog, ExportKind::Csv, cx);
    assert_eq!(path_of(&dialog, cx), manifest, "not one of our extensions");
    click("start-export", cx);
    assert_eq!(dialog.read_with(cx, |dialog, _| dialog.risks().len()), 1);

    choose(&dialog, ExportKind::JsonLines, cx);
    assert!(dialog.read_with(cx, |dialog, _| dialog.risks().is_empty()));
    click("start-export", cx);
    assert!(dialog_open(cx), "the existing file is asked about again");
    assert!(jobs(&workspace, cx).is_empty());
}

#[gpui::test]
fn an_insert_takes_the_table_the_result_comes_from(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_with_table(Some("public.orders"), cx);
    run_script(&workspace, "select 3", cx);
    let dialog = open_from_toolbar(&workspace, cx);
    assert!(lookup_requests(&sent).is_empty(), "asked only for INSERT");

    click("format-sql_insert", cx);
    assert_eq!(table_of(&dialog, cx), "public.orders");
    assert!(cx.debug_bounds("table-hint").is_none());
    choose(&dialog, ExportKind::Csv, cx);
    choose(&dialog, ExportKind::SqlInsert, cx);
    assert_eq!(lookup_requests(&sent).len(), 1);

    type_path(&dialog, "//nonexistent-dbased-test/share/a.sql", cx);
    click("start-export", cx);
    assert_eq!(
        exported_formats(&sent),
        [ExportFormat::SqlInsert {
            table: "public.orders".to_string()
        }]
    );
}

#[gpui::test]
fn export_waits_for_a_usable_table_name_and_keeps_the_typed_one(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_with_table(None, cx);
    run_script(&workspace, "select 3", cx);
    let dialog = open_from_toolbar(&workspace, cx);
    choose(&dialog, ExportKind::SqlInsert, cx);
    type_path(&dialog, "//nonexistent-dbased-test/share/a.sql", cx);
    assert!(cx.debug_bounds("table-hint").is_some());

    click("start-export", cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(dialog_open(cx));
    assert!(exported_formats(&sent).is_empty());

    type_table(&dialog, "public.", cx);
    click("start-export", cx);
    assert!(exported_formats(&sent).is_empty());

    type_table(&dialog, "mine", cx);
    let request = lookup_requests(&sent)[0];
    let table = Some("public.orders".to_string());
    apply(&workspace, Event::SourceTableLoaded { request, table }, cx);
    assert_eq!(table_of(&dialog, cx), "public.mine");

    click("start-export", cx);
    assert!(!dialog_open(cx));
}

#[gpui::test]
fn the_dialog_keeps_its_height_between_formats(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 3", cx);
    let dialog = open_from_toolbar(&workspace, cx);
    let mut tops = Vec::new();
    for kind in ExportKind::ALL {
        choose(&dialog, kind, cx);
        let statement = cx.debug_bounds("statement-text").expect("the statement");
        tops.push(statement.top());
    }
    assert!(tops.windows(2).all(|pair| pair[0] == pair[1]), "{tops:?}");
}

#[gpui::test]
fn the_end_message_says_what_was_left_out(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let dialog = open_for(&workspace, "sleep", cx);
    type_path(&dialog, TARGET, cx);
    click("start-export", cx);
    click("confirm-export", cx);
    let request = jobs(&workspace, cx)[0].request;
    assert!(cx.debug_bounds("export-note").is_none());

    apply(
        &workspace,
        Event::ExportFinished {
            request,
            status: ExportStatus::Completed,
            rows_written: 3,
            bytes_written: 48,
            notes: vec![ExportNote::ValuesCut(1)],
        },
        cx,
    );

    let job = &jobs(&workspace, cx)[0];
    assert_eq!(job.phase, ExportPhase::Completed);
    assert_eq!(
        job.note_lines(),
        ["1 value was cut: Excel holds 32,767 characters per cell"]
    );
    click("background-text", cx);
    assert!(cx.debug_bounds("export-note").is_some());
}

fn many_lines(lines: usize) -> String {
    let columns: Vec<String> = (0..lines - 2).map(|one| format!("  c{one},")).collect();
    format!("select\n{}\n  1 from t", columns.join("\n"))
}

fn buttons_on_screen(cx: &mut VisualTestContext) -> bool {
    let height = cx.update(|window, _| window.viewport_size().height);
    cx.debug_bounds("start-export")
        .is_some_and(|button| button.bottom() <= height)
}

#[gpui::test]
fn a_long_statement_shows_its_start_and_draws_only_what_is_on_screen(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let sql = many_lines(50_000);
    let started = Instant::now();
    open_for(&workspace, &sql, cx);
    // @NOTE: reported, not asserted: a bound would depend on the machine.
    eprintln!("50,000 lines opened in {:?}", started.elapsed());

    assert!(cx.debug_bounds("statement-row-3").is_some());
    assert!(cx.debug_bounds("statement-row-4").is_none());
    assert!(buttons_on_screen(cx));

    click("show-statement", cx);
    assert!(cx.debug_bounds("show-statement").is_none());
    assert!(cx.debug_bounds("statement-row-5").is_some());
    assert!(cx.debug_bounds("statement-row-40").is_none());
    assert!(buttons_on_screen(cx));
}

#[gpui::test]
fn a_short_statement_has_nothing_to_show_more_of(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    open_for(&workspace, &many_lines(4), cx);
    assert!(cx.debug_bounds("statement-row-3").is_some());
    assert!(cx.debug_bounds("show-statement").is_none());
}
