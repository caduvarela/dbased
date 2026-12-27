//! Loading a result in portions (docs/PROJECT.md 26.1).

use std::time::Duration;

use dbased_commands::{Command, fake::FakeCore};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};

use super::{Sent, click, commands, launch_on, run_script, settle};
use crate::{grid::Grid, workspace::Workspace};

pub(super) fn shown(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector).is_some()
}

pub(super) fn launch_portioned(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Sent, &mut VisualTestContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new().portioned(), cx);
    settle(cx);
    (workspace, sent, cx)
}

fn grid(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<Grid> {
    let tables = workspace.read_with(cx, |workspace, cx| workspace.result_tables(cx));
    tables.first().cloned().expect("a result grid")
}

fn rows(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> u64 {
    let grid = grid(workspace, cx);
    grid.read_with(cx, |grid, cx| grid.delegate(cx).total_rows())
}

fn loads(sent: &Sent) -> Vec<Option<u64>> {
    commands(sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::LoadMore { rows, .. } => Some(rows),
            _ => None,
        })
        .collect()
}

/// Moves to the last loaded row with the keyboard.
fn go_to_the_end(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-2");
    settle(cx);
    cx.simulate_keystrokes("ctrl-down");
    settle(cx);
}

fn run_again_by_counting(cx: &mut VisualTestContext) {
    click("count-rows", cx);
}

#[gpui::test]
fn the_button_loads_the_next_portion(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 2500", cx);
    assert!(shown("result-status:1,000+ rows", cx));
    assert!(!shown("result-notice", cx));
    assert_eq!(loads(&sent), []);

    click("load-more", cx);
    assert!(shown("result-status:2,000+ rows", cx));
    assert_eq!(rows(&workspace, cx), 2_000);

    click("load-more", cx);
    assert!(shown("result-status:all 2,500 rows", cx));
    assert!(!shown("load-more", cx));
    assert_eq!(loads(&sent), [Some(1_000), Some(1_000)]);
}

// @NOTE: Ctrl+Down does not go to the last row in the library's grid.
#[cfg(not(feature = "table-grid"))]
#[gpui::test]
fn reaching_the_end_of_the_grid_loads_one_portion(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 9000", cx);

    go_to_the_end(cx);

    assert_eq!(loads(&sent), [Some(1_000)]);
    assert_eq!(rows(&workspace, cx), 2_000);
    // @NOTE: the cell stays where it was; the new rows come below it.
    let grid = grid(&workspace, cx);
    let selected = grid.read_with(cx, |grid, cx| grid.selected_cell(cx));
    assert_eq!(selected.map(|(row, _)| row), Some(999));
}

#[gpui::test]
fn after_a_pause_ended_only_the_button_loads_and_it_runs_again(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 2500", cx);
    run_again_by_counting(cx);

    go_to_the_end(cx);
    assert_eq!(loads(&sent), []);
    let grid = grid(&workspace, cx);
    let selected = grid.read_with(cx, |grid, cx| grid.selected_cell(cx));
    assert!(selected.is_some());

    click("load-more", cx);

    assert_eq!(loads(&sent), [Some(1_000)]);
    assert!(shown("result-status:2,000 of 2,500 rows", cx));
    assert_eq!(rows(&workspace, cx), 2_000);
    // Every row was replaced; the selection and the grid stayed.
    assert_eq!(grid, self::grid(&workspace, cx));
    let after = grid.read_with(cx, |grid, cx| grid.selected_cell(cx));
    assert_eq!(after, selected);
    let text = grid.read_with(cx, |grid, cx| grid.delegate(cx).cell_text(999, 0, cx));
    assert!(!text.is_empty());
}

#[gpui::test]
fn the_value_viewer_asks_again_when_every_row_was_replaced(cx: &mut TestAppContext) {
    let fetched = |sent: &Sent| {
        let all = commands(sent);
        let values = all.iter();
        values
            .filter(|command| matches!(command, Command::FetchValue { .. }))
            .count()
    };
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 2500", cx);
    run_again_by_counting(cx);
    go_to_the_end(cx);
    click("show-value", cx);
    wait_for_the_value(cx);
    assert_eq!(fetched(&sent), 1);

    click("load-more", cx);
    wait_for_the_value(cx);

    assert_eq!(fetched(&sent), 2);
}

fn wait_for_the_value(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(500));
    settle(cx);
}

#[gpui::test]
fn a_size_chosen_in_the_menu_is_kept_by_the_tab(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 2500", cx);

    let split = cx.debug_bounds("load-more").expect("the button");
    let caret = point(split.right() - px(6.0), split.center().y);
    cx.simulate_click(caret, Modifiers::none());
    settle(cx);
    cx.simulate_keystrokes("down enter");
    settle(cx);

    assert_eq!(loads(&sent), [Some(200)]);
    assert!(shown("result-status:1,200+ rows", cx));
    let chosen = |command: &Command| {
        matches!(
            command,
            Command::SetPortionRows {
                rows: Some(200),
                ..
            }
        )
    };
    assert!(commands(&sent).iter().any(chosen));

    run_script(&workspace, "select 2500", cx);
    assert!(shown("result-status:200+ rows", cx));
}

#[gpui::test]
fn loading_shows_that_it_runs_and_can_be_cancelled(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 2500 slow", cx);

    click("load-more", cx);
    assert!(shown("result-status:1,000 rows...", cx));
    assert!(shown("cancel-load", cx));
    assert!(!shown("load-more", cx));

    click("cancel-load", cx);
    assert!(shown("result-status:Cancelled after 1,000 rows", cx));
    let cancelled = commands(&sent)
        .iter()
        .any(|command| matches!(command, Command::Cancel { .. }));
    assert!(cancelled);
    let tab = workspace.read_with(cx, |workspace, cx| {
        let tab = workspace.state().read(cx).tabs.active();
        tab.map(|tab| tab.activity.is_busy())
    });
    assert_eq!(tab, Some(false));
}

#[gpui::test]
fn escape_cancels_a_load_and_scrolling_does_not_start_it_again(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    run_script(&workspace, "select 2500 slow", cx);
    go_to_the_end(cx);
    assert!(shown("cancel-load", cx));

    // @NOTE: in the grid the first Escape clears the selection, as everywhere else.
    cx.simulate_keystrokes("escape escape");
    settle(cx);
    assert!(!shown("cancel-load", cx));
    go_to_the_end(cx);

    assert_eq!(loads(&sent).len(), 1);
}

#[gpui::test]
fn the_texts_follow_the_language(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_portioned(cx);
    crate::i18n::set_locale(crate::i18n::PORTUGUESE);
    run_script(&workspace, "select 2500", cx);
    assert!(shown("result-status:1.000+ linhas", cx));
    click("load-more", cx);
    click("load-more", cx);
    assert!(shown("result-status:todas as 2.500 linhas", cx));
}

#[gpui::test]
fn the_load_and_the_count_do_not_move_the_buttons(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_portioned(cx);
    run_script(&workspace, "select 3", cx);
    let alone = cx.debug_bounds("result-bar").expect("the bar");

    run_script(&workspace, "select 2500", cx);

    assert_eq!(cx.debug_bounds("result-bar"), Some(alone));
}
