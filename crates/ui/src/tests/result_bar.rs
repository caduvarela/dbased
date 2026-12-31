//! The result bar in the tab row (docs/PROJECT.md 25.1).

use dbased_commands::{DatabaseError, Event, ResultId, ResultOutcome, ResultStatus};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use gpui_component::dock::DockPlacement;

use super::{click, dialog_open, launch, run_script, settle};
use crate::{
    results_panel::ResultPanel,
    settings::{Language, Setting},
    workspace::Workspace,
};

const DOCK_WIDTH: f32 = 700.0;

fn narrow_the_dock(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let explorer = workspace.read_with(cx, |workspace, _| workspace.explorer_width());
    cx.simulate_resize(size(px(DOCK_WIDTH + explorer), px(700.0)));
    settle(cx);
}

fn bounds(selector: &'static str, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"))
}

fn shown(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn last_result(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> ResultId {
    workspace
        .read_with(cx, |workspace, cx| {
            let tab = workspace.state().read(cx).tabs.active()?;
            tab.results.last().copied()
        })
        .expect("a result")
}

fn shown_panel(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<ResultPanel> {
    workspace
        .read_with(cx, |workspace, cx| {
            let tab = workspace.state().read(cx).tabs.active()?;
            tab.results
                .iter()
                .filter_map(|result| workspace.result_panel(*result, cx))
                .find(|panel| panel.read(cx).is_shown())
        })
        .expect("a shown result")
}

fn first_column_width(panel: &Entity<ResultPanel>, cx: &mut VisualTestContext) -> f32 {
    let grid = panel
        .read_with(cx, |panel, _| panel.table().cloned())
        .expect("a grid");
    let width = grid.read_with(cx, |grid, cx| grid.col_width(0, cx));
    f32::from(width.expect("a width"))
}

/// Sends `event` to the state the way the client does with what the Core says.
fn arrive(workspace: &Entity<Workspace>, event: Event, cx: &mut VisualTestContext) {
    let state = workspace.read_with(cx, |workspace, _| workspace.state().clone());
    state.update(cx, |state, cx| {
        state.apply(event);
        cx.notify();
    });
    settle(cx);
}

fn toggle_results_dock(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let dock = workspace.read_with(cx, |workspace, _| workspace.dock().clone());
    dock.update_in(cx, |dock, window, cx| {
        dock.toggle_dock(DockPlacement::Bottom, window, cx);
    });
    settle(cx);
}

fn outcome(status: ResultStatus, rows: u64) -> ResultOutcome {
    ResultOutcome {
        status,
        rows_received: rows,
        rows_affected: None,
        partial: false,
        error: None,
        cancel_error: None,
        failure: None,
        transaction_rolled_back: false,
    }
}

fn syntax_error() -> DatabaseError {
    DatabaseError {
        sqlstate: "42601".to_string(),
        message: "syntax error".to_string(),
        detail: None,
        hint: None,
        position: None,
    }
}

#[gpui::test]
fn the_bar_keeps_its_place_however_many_result_tabs_there_are(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    narrow_the_dock(&workspace, cx);
    run_script(&workspace, "select 1", cx);
    let alone = bounds("result-bar", cx);

    let script = "select 1;\n".repeat(30);
    run_script(&workspace, &script, cx);
    let window = cx.update(|window, _| window.viewport_size());
    let crowded = bounds("result-bar", cx);
    // @NOTE: tabs that do not fit get the library's menu button after the bar, which moves
    // left by the width of that button and no further.
    assert_eq!((crowded.size, crowded.top()), (alone.size, alone.top()));
    assert!(crowded.right() <= window.width);
    run_script(&workspace, &"select 1;\n".repeat(60), cx);
    assert_eq!(bounds("result-bar", cx), crowded);
    // @NOTE: tab 0 shares its selector with the editor's; the second is a result only.
    let all_tabs = bounds("dock-tab-29", cx).right() - bounds("dock-tab-1", cx).left();
    assert!(all_tabs > px(DOCK_WIDTH), "the tabs overflow: {all_tabs:?}");

    let last_tab = bounds("dock-tab-29", cx);
    assert!(
        last_tab.right() <= crowded.left(),
        "the shown tab is whole: {last_tab:?} {crowded:?}"
    );

    let panel = shown_panel(&workspace, cx);
    let before = first_column_width(&panel, cx);
    click("autosize-columns", cx);
    assert!(first_column_width(&panel, cx) < before);
    click("export-csv", cx);
    assert!(dialog_open(cx));
}

#[gpui::test]
fn the_count_in_the_tab_row_follows_the_rows(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "sleep", cx);
    assert!(shown("result-status:0 rows...", cx));

    let result = last_result(&workspace, cx);
    let progress = Event::ResultProgress {
        result,
        rows_buffered: 1_500,
    };
    arrive(&workspace, progress, cx);
    assert!(shown("result-status:1,500 rows...", cx));

    let finished = Event::ResultFinished {
        result,
        outcome: outcome(ResultStatus::Cancelled, 1_600),
    };
    arrive(&workspace, finished, cx);
    assert!(shown("result-status:Cancelled after 1,600 rows", cx));
    assert!(!shown("result-notice", cx));
}

#[gpui::test]
fn a_truncated_result_says_so_in_a_band_above_the_grid(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 9000000", cx);
    assert!(shown("result-status:5,000,000 rows", cx));
    let band = bounds("result-notice", cx);
    assert!(band.top() >= bounds("result-bar", cx).bottom());
}

#[gpui::test]
fn an_error_after_rows_is_a_band_and_the_bar_says_one_word(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 3", cx);
    assert!(!shown("result-notice", cx));

    let mut failed = outcome(ResultStatus::Failed, 3);
    failed.error = Some(syntax_error());
    let finished = Event::ResultFinished {
        result: last_result(&workspace, cx),
        outcome: failed,
    };
    arrive(&workspace, finished, cx);
    assert!(shown("result-status:Failed", cx));
    assert!(shown("result-notice", cx));
}

#[gpui::test]
fn a_failure_without_a_grid_is_said_in_the_body_only(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "fail now", cx);
    assert!(shown("result-status:Failed", cx));
    assert!(!shown("result-notice", cx));
    assert!(!shown("export-csv", cx));
    assert!(!shown("autosize-columns", cx));
}

#[gpui::test]
fn a_rolled_back_result_has_its_band_and_no_other(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 3", cx);
    let mut rolled_back = outcome(ResultStatus::Completed, 3);
    rolled_back.transaction_rolled_back = true;
    let finished = Event::ResultFinished {
        result: last_result(&workspace, cx),
        outcome: rolled_back,
    };
    arrive(&workspace, finished, cx);
    assert!(shown("rolled-back-notice", cx));
    assert!(!shown("result-notice", cx));
    assert!(shown("result-status:3 rows", cx));
}

#[gpui::test]
fn a_collapsed_dock_shows_neither_count_nor_buttons(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 1", cx);
    assert!(shown("result-bar", cx));

    toggle_results_dock(&workspace, cx);
    assert!(!workspace.read_with(cx, |workspace, cx| workspace.bottom_dock_open(cx)));
    for selector in ["result-bar", "export-csv", "autosize-columns"] {
        assert!(!shown(selector, cx), "{selector}");
    }

    toggle_results_dock(&workspace, cx);
    assert!(shown("result-bar", cx));
}

#[gpui::test]
fn the_bar_and_the_band_follow_the_language(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 9000000", cx);
    assert!(shown("result-status:5,000,000 rows", cx));

    workspace.update_in(cx, |workspace, window, cx| {
        let language = Setting::Language(Language::Portuguese);
        workspace.change_setting(language, window, cx);
    });
    settle(cx);
    assert!(shown("result-status:5.000.000 linhas", cx));
    assert!(shown("result-notice", cx));
}
