//! Daily use of the grid (docs/PROJECT.md 32.5): sorting from the header, its menu, double
//! click, loading every row and reading JSON inside strings.

use std::time::Duration;

use dbased_commands::{Command, LimitKey, SortDirection, fake::FakeCore};
use gpui::{
    Entity, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};

use super::grid::{Grid, cell_origin, column_width, grid, result_grid, row_height, users};
use super::portions::{launch_portioned, shown};
use super::{Sent, click, commands, launch_on, run_script, settle};

fn header(column: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
    let selector: &'static str = Box::leak(format!("column-header-{column}").into_boxed_str());
    let bounds = cx.debug_bounds(selector).expect("the header");
    // @NOTE: left of the middle, away from the edge handles of a narrow column.
    bounds.origin + point(px(20.), bounds.size.height / 2.)
}

fn click_header(column: usize, cx: &mut VisualTestContext) {
    let position = header(column, cx);
    // @NOTE: apart in time, so that two clicks are not one double click.
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.simulate_click(position, Modifiers::none());
    settle(cx);
}

/// Opens the menu of a header and takes its `steps`th enabled entry.
fn header_menu(column: usize, steps: usize, cx: &mut VisualTestContext) {
    let position = header(column, cx);
    cx.simulate_mouse_down(position, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(position, MouseButton::Right, Modifiers::none());
    settle(cx);
    for _ in 0..steps {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter");
    settle(cx);
}

fn text(grid: &Grid, row: usize, column: usize, cx: &mut VisualTestContext) -> String {
    grid.read_with(cx, |grid, cx| grid.delegate(cx).cell_text(row, column, cx))
}

fn first_column(grid: &Grid, rows: usize, cx: &mut VisualTestContext) -> Vec<String> {
    (0..rows).map(|row| text(grid, row, 0, cx)).collect()
}

fn browse_sorts(sent: &Sent) -> Vec<Option<SortDirection>> {
    let all = commands(sent).into_iter();
    all.filter_map(|command| match command {
        Command::SortBrowse { sort, .. } => Some(sort.map(|key| key.direction)),
        _ => None,
    })
    .collect()
}

#[gpui::test]
fn header_clicks_sort_a_table_on_the_server(cx: &mut TestAppContext) {
    let (_workspace, panel, sent, cx) = users(cx);
    let grid = grid(&panel, cx);
    let by_key = first_column(&grid, 3, cx);

    click_header(0, cx);
    assert!(shown("sort-ascending-0", cx));
    click_header(0, cx);
    assert!(shown("sort-descending-0", cx));
    assert_ne!(first_column(&grid, 3, cx), by_key);
    click_header(0, cx);
    assert!(!shown("sort-ascending-0", cx) && !shown("sort-descending-0", cx));
    assert_eq!(first_column(&grid, 3, cx), by_key);

    let asked = [
        Some(SortDirection::Ascending),
        Some(SortDirection::Descending),
        None,
    ];
    assert_eq!(browse_sorts(&sent), asked);
}

#[gpui::test]
fn header_clicks_sort_the_loaded_rows_of_a_result(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "select 5", cx);
    let grid = result_grid(&workspace, cx);
    settle(cx);
    let arrived = first_column(&grid, 5, cx);

    click_header(0, cx);
    click_header(0, cx);

    let mut reversed = arrived.clone();
    reversed.reverse();
    assert_eq!(first_column(&grid, 5, cx), reversed);
    assert!(shown("sort-descending-0", cx));
    // Every row is loaded, so there is nothing to warn of.
    assert!(!shown("sorted-part-notice", cx));
    assert!(browse_sorts(&sent).is_empty());
}

#[gpui::test]
fn rows_loaded_after_a_sort_join_it_and_the_part_is_said(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_portioned(cx);
    run_script(&workspace, "select 1500", cx);
    let grid = result_grid(&workspace, cx);
    settle(cx);
    click_header(0, cx);
    click_header(0, cx);
    assert!(shown("sorted-part-notice", cx));
    let top_of_part = text(&grid, 0, 0, cx);

    click("load-more", cx);
    settle(cx);

    assert_ne!(text(&grid, 0, 0, cx), top_of_part);
    assert!(!shown("sorted-part-notice", cx));
}

#[gpui::test]
fn staged_edits_keep_the_order_as_it_is(cx: &mut TestAppContext) {
    let (workspace, panel, sent, cx) = users(cx);
    let grid = grid(&panel, cx);
    grid.update_in(cx, |grid, window, cx| {
        gpui::Focusable::focus_handle(grid, cx).focus(window, cx);
        grid.set_selected_cell(0, 1, cx);
    });
    settle(cx);
    cx.simulate_keystrokes("f2");
    settle(cx);
    cx.simulate_input("x");
    cx.simulate_keystrokes("enter");
    settle(cx);

    click_header(0, cx);

    assert!(browse_sorts(&sent).is_empty());
    let notice = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    });
    let expected = "Apply or discard the changes to sort.";
    assert_eq!(notice.as_deref(), Some(expected));
}

#[gpui::test]
fn a_double_click_on_an_edge_does_not_sort(cx: &mut TestAppContext) {
    let (_workspace, panel, sent, cx) = users(cx);
    let grid = grid(&panel, cx);
    let bounds = cx.debug_bounds("column-header-0").expect("the header");
    let edge = point(bounds.right() - px(2.), bounds.center().y);

    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            position: edge,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: edge,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
    }
    settle(cx);

    assert!(browse_sorts(&sent).is_empty());
    assert!(column_width(&grid, 0, cx) > px(0.));
}

#[gpui::test]
fn the_header_menu_sorts_hides_and_copies_the_name(cx: &mut TestAppContext) {
    let (_workspace, panel, sent, cx) = users(cx);
    let grid = grid(&panel, cx);
    let hidden = |cx: &mut VisualTestContext| {
        grid.read_with(cx, |grid, cx| grid.delegate(cx).hidden_columns())
    };
    let left =
        |selector, cx: &mut VisualTestContext| cx.debug_bounds(selector).expect("a header").left();
    let first = left("column-header-0", cx);

    // Ascending, descending, hide: entries not offered are stepped over.
    header_menu(0, 3, cx);
    assert_eq!(hidden(cx), [0]);
    assert!(!shown("column-header-0", cx));
    assert_eq!(left("column-header-1", cx), first);

    grid.update_in(cx, |grid, window, cx| {
        gpui::Focusable::focus_handle(grid, cx).focus(window, cx);
        grid.set_selected_cell(0, 1, cx);
    });
    cx.simulate_keystrokes("left");
    settle(cx);
    let selected = grid.read_with(cx, |grid, cx| grid.selected_cell(cx));
    assert_eq!(selected, Some((0, 1)), "keys do not reach a hidden column");

    cx.simulate_keystrokes("ctrl-a ctrl-c");
    settle(cx);
    let copied = commands(&sent)
        .into_iter()
        .find_map(|command| match command {
            Command::CopyRows { selection, .. } => Some(selection.columns),
            _ => None,
        });
    let copied = copied.expect("a copy");
    assert!(!copied.is_empty() && !copied.contains(&0), "{copied:?}");

    header_menu(1, 6, cx);
    let name = cx.read_from_clipboard().and_then(|item| item.text());
    let expected = grid.read_with(cx, |grid, cx| grid.delegate(cx).column(1).name.to_string());
    assert_eq!(name, Some(expected));

    // Show all comes after hide.
    header_menu(1, 4, cx);
    assert!(hidden(cx).is_empty());

    header_menu(0, 2, cx);
    assert!(shown("sort-descending-0", cx));
}

#[gpui::test]
fn a_double_click_on_a_result_shows_the_value(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    run_script(&workspace, "select 5", cx);
    let grid = result_grid(&workspace, cx);
    settle(cx);
    let cell = cell_origin(&grid, 1, 0, cx) + point(px(8.), row_height() / 2.);

    double_click(cell, cx);

    assert!(shown("value-panel", cx));
}

#[gpui::test]
fn a_double_click_edits_where_it_can(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    let cell = cell_origin(&grid, 1, 1, cx) + point(px(8.), row_height() / 2.);

    double_click(cell, cx);

    assert!(shown("cell-editor", cx));
    assert!(!shown("value-panel", cx));
}

fn double_click(position: Point<Pixels>, cx: &mut VisualTestContext) {
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
    }
    settle(cx);
}

fn set_ask_limit(rows: u64, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-,");
    settle(cx);
    click("settings-limits", cx);
    click("limit-load_all_ask_rows", cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(&rows.to_string());
    cx.simulate_keystrokes("enter");
    settle(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
}

fn loaded(grid: &Grid, cx: &mut VisualTestContext) -> u64 {
    grid.read_with(cx, |grid, cx| grid.delegate(cx).total_rows())
}

#[gpui::test]
fn load_all_brings_every_row_under_the_limit(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_portioned(cx);
    run_script(&workspace, "select 9000", cx);
    let grid = result_grid(&workspace, cx);

    click("load-all", cx);

    assert_eq!(loaded(&grid, cx), 9_000);
    assert!(!shown("load-all-question", cx));
    assert!(!shown("load-all", cx));
}

#[gpui::test]
fn load_all_asks_before_going_past_the_limit(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    set_ask_limit(2_000, cx);
    let changed = commands(&sent).into_iter().any(|command| {
        matches!(command, Command::SetLimits { changes, .. }
            if changes == [(LimitKey::LoadAllAskRows, 2_000)])
    });
    assert!(changed);
    run_script(&workspace, "select 9000", cx);
    let grid = result_grid(&workspace, cx);

    click("load-all", cx);
    assert_eq!(loaded(&grid, cx), 2_000);
    assert!(shown("load-all-question", cx));
    click("load-all-no", cx);
    assert!(!shown("load-all-question", cx));
    assert_eq!(loaded(&grid, cx), 2_000);

    click("load-all", cx);
    click("load-all-yes", cx);
    assert_eq!(loaded(&grid, cx), 9_000);
}

#[gpui::test]
fn a_counted_result_is_asked_about_before_any_row_is_read(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_portioned(cx);
    set_ask_limit(2_000, cx);
    run_script(&workspace, "select 9000", cx);
    let grid = result_grid(&workspace, cx);
    click("count-rows", cx);

    click("load-all", cx);

    assert!(shown("load-all-question", cx));
    assert_eq!(loaded(&grid, cx), 1_000);
    let loads = commands(&sent)
        .into_iter()
        .filter(|command| matches!(command, Command::LoadMore { .. }));
    assert_eq!(loads.count(), 0);
}

/// Wheel notches to the far end of both axes, again while more rows come.
fn wheel_to_the_far_corner(grid: &Grid, cx: &mut VisualTestContext) {
    let position = grid.read_with(cx, |grid, cx| grid.viewport(cx).center());
    let mut reached = None;
    for _ in 0..50 {
        for delta in [point(-300., 0.), point(0., -3000.)] {
            cx.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Lines(delta),
                ..Default::default()
            });
            cx.run_until_parked();
        }
        while cx.update(|window, cx| window.simulate_next_frame(cx)) > 0 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.run_until_parked();
        }
        let now = grid.read_with(cx, |grid, cx| grid.scroll_position(cx));
        if reached == Some(now) {
            return;
        }
        reached = Some(now);
    }
    panic!("the end was never reached");
}

fn assert_clear_of_the_bars(grid: &Grid, cx: &mut VisualTestContext) {
    let (rows, columns) = grid.read_with(cx, |grid, cx| {
        let delegate = grid.delegate(cx);
        (delegate.rows_count(cx), delegate.columns_count())
    });
    let cell = cell_origin(grid, rows - 1, columns - 1, cx);
    let end = cell + point(column_width(grid, columns - 1, cx), row_height());
    let outer = cx.debug_bounds("grid-table").expect("the grid");
    assert!(end.x <= outer.right() - px(16.), "{end:?} in {outer:?}");
    assert!(end.y <= outer.bottom() - px(16.), "{end:?} in {outer:?}");
    let selector: &'static str = Box::leak(format!("column-header-{}", columns - 1).into());
    let header = cx.debug_bounds(selector).expect("the header");
    assert_eq!(header.left(), cell.x);
}

#[gpui::test]
fn animated_scrolling_ends_with_the_last_cell_clear_in_a_table(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid: Grid = grid(&panel, cx);

    wheel_to_the_far_corner(&grid, cx);

    assert_clear_of_the_bars(&grid, cx);
}

#[gpui::test]
fn animated_scrolling_ends_with_the_last_cell_clear_in_a_result(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    cx.simulate_resize(gpui::size(px(800.), px(600.)));
    run_script(&workspace, "select 200 30", cx);
    let grid: Entity<crate::grid::Grid> = result_grid(&workspace, cx);
    settle(cx);

    wheel_to_the_far_corner(&grid, cx);

    assert_clear_of_the_bars(&grid, cx);
}

#[gpui::test]
fn json_inside_a_string_is_read_on_request_and_left_again(cx: &mut TestAppContext) {
    let (_workspace, panel, sent, cx) = users(cx);
    let grid = grid(&panel, cx);
    grid.update_in(cx, |grid, window, cx| {
        gpui::Focusable::focus_handle(grid, cx).focus(window, cx);
        grid.set_selected_cell(0, 1, cx);
    });
    settle(cx);
    cx.simulate_keystrokes("f2");
    settle(cx);
    cx.simulate_keystrokes(&["backspace"; 40].join(" "));
    cx.simulate_input(r#""{\"a\":1}""#);
    cx.simulate_keystrokes("enter");
    settle(cx);
    grid.update_in(cx, |grid, window, cx| {
        gpui::Focusable::focus_handle(grid, cx).focus(window, cx);
        grid.set_selected_cell(0, 1, cx);
    });
    cx.simulate_keystrokes("f7");
    settle(cx);
    assert!(shown("value-read-json", cx));
    assert!(!shown("value-original", cx));
    let before = commands(&sent).len();

    click("value-read-json", cx);

    assert!(shown("value-original", cx));
    assert!(!shown("value-read-json", cx));
    click("value-original", cx);
    assert!(shown("value-read-json", cx));
    assert_eq!(commands(&sent).len(), before, "the value is never changed");
}

#[gpui::test]
fn a_refresh_keeps_the_hidden_columns_and_the_order(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let table = grid(&panel, cx);
    click_header(1, cx);
    header_menu(0, 4, cx);

    panel.update(cx, |panel, cx| panel.refresh(cx));
    settle(cx);

    let after = grid(&panel, cx);
    assert_ne!(after, table);
    let hidden = after.read_with(cx, |grid, cx| grid.delegate(cx).hidden_columns());
    assert_eq!(hidden, [0]);
    assert!(shown("sort-ascending-1", cx));
}
