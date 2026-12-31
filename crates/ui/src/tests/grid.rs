//! What the grid does under the pointer (docs/PROJECT.md 21.4). Cells are found by position,
//! so the same tests hold for any way of drawing them: only the helpers know the grid.

use std::time::Duration;

use super::{Sent, browse_ids, launch_on, open_public, open_with_enter, panel, run_script, settle};
#[cfg(not(feature = "table-grid"))]
use crate::state::GridSelection;
use crate::{browse_panel::BrowsePanel, grid, workspace::Workspace};
use dbased_commands::{Command, fake::FakeCore};
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext,
    VisualTestContext, point, px, size,
};
#[cfg(feature = "table-grid")]
use gpui_component::Size;

pub(super) type Grid = Entity<grid::Grid>;

/// Opens `public.users` in a window small enough for its grid to scroll both ways.
pub(super) fn users(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    Entity<BrowsePanel>,
    Sent,
    &mut VisualTestContext,
) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    cx.simulate_resize(size(px(800.), px(600.)));
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let panel = panel(&workspace, browse, cx);
    settle(cx);
    (workspace, panel, sent, cx)
}

pub(super) fn grid(panel: &Entity<BrowsePanel>, cx: &mut VisualTestContext) -> Grid {
    panel.read_with(cx, |panel, _| panel.table().expect("a grid").clone())
}

pub(super) fn selected_cell(grid: &Grid, cx: &mut VisualTestContext) -> Option<(usize, usize)> {
    grid.read_with(cx, |grid, cx| grid.selected_cell(cx))
}

pub(super) fn column_width(grid: &Grid, column: usize, cx: &mut VisualTestContext) -> Pixels {
    grid.read_with(cx, |grid, cx| grid.col_width(column, cx).expect("a column"))
}

pub(super) fn scroll_to(grid: &Grid, row: usize, column: usize, cx: &mut VisualTestContext) {
    grid.update(cx, |grid, cx| {
        grid.scroll_to_row(row, cx);
        grid.scroll_to_col(column, cx);
    });
    settle(cx);
}

#[cfg(not(feature = "table-grid"))]
pub(super) fn row_height() -> Pixels {
    crate::look::Density::default().sizes().grid_row(px(14.0))
}

// @NOTE: the library's table keeps its own row height under every density.
#[cfg(feature = "table-grid")]
pub(super) fn row_height() -> Pixels {
    Size::default().table_row_height()
}

/// The top left corner of a cell, where it is now in the window.
pub(super) fn cell_origin(
    grid: &Grid,
    row: usize,
    column: usize,
    cx: &mut VisualTestContext,
) -> Point<Pixels> {
    let left: Pixels = (0..column).map(|index| column_width(grid, index, cx)).sum();
    grid.read_with(cx, |grid, cx| {
        let origin = grid.viewport(cx).origin;
        let offset = grid.scroll_position(cx);
        point(
            origin.x + grid.gutter_width(cx) + left + offset.x,
            origin.y + row_height() * row as f32 + offset.y,
        )
    })
}

pub(super) fn cell_center(
    grid: &Grid,
    row: usize,
    column: usize,
    cx: &mut VisualTestContext,
) -> Point<Pixels> {
    let width = column_width(grid, column, cx);
    cell_origin(grid, row, column, cx) + point(width / 2., row_height() / 2.)
}

pub(super) fn click(position: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_click(position, Modifiers::none());
    settle(cx);
}

pub(super) fn double_click(position: Point<Pixels>, cx: &mut VisualTestContext) {
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count,
        });
    }
    settle(cx);
}

/// The point on the header where the right edge of `column` is dragged.
pub(super) fn resize_handle(
    grid: &Grid,
    column: usize,
    cx: &mut VisualTestContext,
) -> Point<Pixels> {
    let width = column_width(grid, column, cx);
    cell_origin(grid, 0, column, cx) + point(width - px(2.), -row_height() / 2.)
}

fn drag_edge(grid: &Grid, column: usize, by: Pixels, cx: &mut VisualTestContext) {
    let start = resize_handle(grid, column, cx);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    for step in [0.5, 1.] {
        let position = start + point(by * step, px(0.));
        cx.simulate_mouse_move(position, Some(MouseButton::Left), Modifiers::none());
    }
    let end = start + point(by, px(0.));
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    settle(cx);
}

fn is_focused(panel: &Entity<BrowsePanel>, cx: &mut VisualTestContext) -> bool {
    panel.update_in(cx, |panel, window, cx| panel.is_focused(window, cx))
}

pub(super) fn is_editing(panel: &Entity<BrowsePanel>, cx: &mut VisualTestContext) -> bool {
    panel.read_with(cx, |panel, _| panel.is_editing())
}

fn editor_center(cx: &mut VisualTestContext) -> Point<Pixels> {
    cx.debug_bounds("cell-editor")
        .expect("the field is on screen")
        .center()
}

/// Whether the field lies on the cell: it is inside the cell's padding.
fn field_is_on(grid: &Grid, row: usize, column: usize, cx: &mut VisualTestContext) -> bool {
    let field = editor_center(cx);
    let origin = cell_origin(grid, row, column, cx);
    let end = origin + point(column_width(grid, column, cx), row_height());
    field.x > origin.x && field.x < end.x && field.y > origin.y && field.y < end.y
}

#[gpui::test]
fn a_click_selects_the_cell_under_it_after_scrolling_both_ways(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    scroll_to(&grid, 40, 2, cx);
    let (row, column) = (43, 1);
    let scrolled = grid.read_with(cx, |grid, cx| grid.scroll_position(cx));
    assert!(scrolled.x < px(0.) && scrolled.y < px(0.), "{scrolled:?}");
    let origin = cell_origin(&grid, row, column, cx);
    let width = column_width(&grid, column, cx);
    let inside = [
        point(px(1.), px(1.)),
        point(width - px(3.), px(1.)),
        point(px(1.), row_height() - px(2.)),
        point(width - px(3.), row_height() - px(2.)),
    ];
    for corner in inside {
        grid.update(cx, |grid, cx| grid.clear_selection(cx));
        click(origin + corner, cx);
        assert_eq!(selected_cell(&grid, cx), Some((row, column)), "{corner:?}");
    }
    assert!(is_focused(&panel, cx));
}

#[cfg(not(feature = "table-grid"))]
#[gpui::test]
fn a_second_click_on_a_cell_keeps_the_cell_selected(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    let position = cell_center(&grid, 2, 1, cx);

    click(position, cx);
    click(position, cx);

    assert_eq!(selected_cell(&grid, cx), Some((2, 1)));
}

#[cfg(not(feature = "table-grid"))]
#[gpui::test]
fn a_drag_selects_from_the_pressed_cell_to_the_released_one(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    let pressed = cell_center(&grid, 1, 0, cx);
    let released = cell_center(&grid, 4, 1, cx);

    cx.simulate_mouse_down(pressed, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(released, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(released, MouseButton::Left, Modifiers::none());
    settle(cx);

    let selection = grid.read_with(cx, |grid, cx| grid.selection(cx));
    let expected = GridSelection::Cells {
        anchor: (1, 0),
        active: (4, 1),
    };
    assert_eq!(selection, expected);
}

#[gpui::test]
fn a_right_click_selects_the_cell_and_opens_its_menu(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    let position = cell_center(&grid, 3, 1, cx);
    click(cell_center(&grid, 0, 0, cx), cx);

    cx.simulate_mouse_down(position, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(position, MouseButton::Right, Modifiers::none());
    settle(cx);

    assert_eq!(selected_cell(&grid, cx), Some((3, 1)));
    assert!(!is_focused(&panel, cx));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(is_focused(&panel, cx));
}

#[gpui::test]
fn dragging_an_edge_widens_the_column_and_moves_the_next_ones(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    let before = column_width(&grid, 0, cx);
    let next_before = cell_origin(&grid, 0, 1, cx).x;

    drag_edge(&grid, 0, px(60.), cx);

    let grown = column_width(&grid, 0, cx) - before;
    assert!(grown > px(40.), "{grown:?}");
    assert_eq!(cell_origin(&grid, 0, 1, cx).x, next_before + grown);
    click(cell_origin(&grid, 1, 1, cx) + point(px(1.), px(5.)), cx);
    assert_eq!(selected_cell(&grid, cx), Some((1, 1)));
}

#[gpui::test]
fn a_double_click_on_an_edge_fits_the_column(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    let fitted = {
        grid.update_in(cx, |grid, window, cx| grid.fit_col(1, window, cx));
        settle(cx);
        column_width(&grid, 1, cx)
    };
    drag_edge(&grid, 1, px(80.), cx);
    assert!(column_width(&grid, 1, cx) > fitted);

    double_click(resize_handle(&grid, 1, cx), cx);

    assert_eq!(column_width(&grid, 1, cx), fitted);
}

#[gpui::test]
fn a_double_click_on_a_cell_opens_its_field(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);

    double_click(cell_center(&grid, 2, 1, cx), cx);

    assert!(is_editing(&panel, cx));
    assert!(field_is_on(&grid, 2, 1, cx));
}

#[gpui::test]
fn the_field_stays_on_its_cell_through_scrolling_resizing_and_new_rows(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    double_click(cell_center(&grid, 2, 1, cx), cx);
    cx.simulate_input("!");
    settle(cx);

    scroll_to(&grid, 100, 0, cx);
    assert!(cx.debug_bounds("cell-editor").is_none());
    scroll_to(&grid, 0, 0, cx);
    assert!(is_editing(&panel, cx));
    assert!(field_is_on(&grid, 2, 1, cx));

    drag_edge(&grid, 0, px(50.), cx);
    assert!(field_is_on(&grid, 2, 1, cx));
    panel.update_in(cx, |panel, window, cx| panel.commit_edit(window, cx));
    settle(cx);
    let text = grid.read_with(cx, |grid, cx| grid.delegate(cx).cell_text(2, 1, cx));
    assert!(text.ends_with('!'), "{text}");

    panel.update_in(cx, |panel, window, cx| panel.add_row(window, cx));
    settle(cx);
    double_click(cell_center(&grid, 3, 1, cx), cx);
    assert!(field_is_on(&grid, 3, 1, cx));
    let text = grid.read_with(cx, |grid, cx| grid.delegate(cx).cell_text(3, 1, cx));
    assert!(text.ends_with('!'), "{text}");
}

#[gpui::test]
fn end_and_home_keep_the_selected_cell_on_screen_on_a_thousand_columns(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    cx.simulate_resize(size(px(800.), px(600.)));
    run_script(&workspace, "select 20 1000", cx);
    let grid = workspace.read_with(cx, |workspace, cx| {
        workspace.result_tables(cx).first().cloned()
    });
    let grid = grid.expect("a result grid");
    settle(cx);
    click(cell_center(&grid, 1, 0, cx), cx);

    for (keys, column) in [("end", 999), ("home", 0)] {
        cx.simulate_keystrokes(keys);
        settle(cx);
        assert_eq!(selected_cell(&grid, cx), Some((1, column)));
        let center = cell_center(&grid, 1, column, cx);
        let viewport = grid.read_with(cx, |grid, cx| grid.viewport(cx));
        assert!(
            center.x > viewport.left() && center.x < px(800.),
            "{center:?}"
        );
    }
}

#[gpui::test]
fn a_jump_asks_for_the_same_rows(cx: &mut TestAppContext) {
    let (workspace, sent, cx) = launch_on(FakeCore::new(), cx);
    cx.simulate_resize(size(px(800.), px(600.)));
    run_script(&workspace, "select 10000", cx);
    let grid = workspace.read_with(cx, |workspace, cx| {
        workspace.result_tables(cx).first().cloned()
    });
    let grid = grid.expect("a result grid");
    settle(cx);
    sent.lock().expect("the log").clear();

    scroll_to(&grid, 5000, 0, cx);

    let windows: Vec<(u64, u64)> = sent
        .lock()
        .expect("the log")
        .iter()
        .filter_map(|command| match command {
            Command::FetchRows { start, count, .. } => Some((*start, u64::from(*count))),
            _ => None,
        })
        .collect();
    assert_eq!(windows, [(4800, 200), (5000, 200), (5200, 200)]);
}

pub(super) fn result_grid(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Grid {
    let grid = workspace.read_with(cx, |workspace, cx| {
        workspace.result_tables(cx).first().cloned()
    });
    grid.expect("a result grid")
}

#[gpui::test]
fn only_the_cells_in_view_are_asked_for_their_text(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    cx.simulate_resize(size(px(800.), px(600.)));
    run_script(&workspace, "select 200 1000", cx);
    let grid = result_grid(&workspace, cx);
    settle(cx);
    grid.read_with(cx, |grid, cx| grid.delegate(cx).take_asked());

    grid.update(cx, |grid, cx| grid.update_delegate(cx, |_, _| {}));
    cx.run_until_parked();

    let asked = grid.read_with(cx, |grid, cx| grid.delegate(cx).take_asked());
    assert!(asked > 0 && asked < 400, "{asked} of 200,000 cells");
}

#[gpui::test]
fn an_idle_grid_asks_for_no_frame(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    click(cell_center(&grid, 2, 1, cx), cx);
    cx.executor().advance_clock(Duration::from_secs(10));
    cx.run_until_parked();
    while cx.update(|window, cx| window.simulate_next_frame(cx)) > 0 {
        cx.run_until_parked();
    }
    grid.read_with(cx, |grid, cx| grid.delegate(cx).take_asked());

    cx.executor().advance_clock(Duration::from_secs(10));
    cx.run_until_parked();

    let asked = grid.read_with(cx, |grid, cx| grid.delegate(cx).take_asked());
    assert_eq!(asked, 0);
}

// @NOTE: a test window cannot turn accessibility on, so the nodes are read where they are
// built. The library's table makes its own.
#[cfg(not(feature = "table-grid"))]
#[gpui::test]
fn a_painted_cell_tells_its_text_and_whether_it_is_selected(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    click(cell_center(&grid, 2, 1, cx), cx);
    let expected = grid.read_with(cx, |grid, cx| grid.delegate(cx).cell_text(2, 1, cx));

    let nodes = grid.read_with(cx, |grid, cx| grid.accessible_cells(cx));

    let selected: Vec<_> = nodes
        .iter()
        .filter(|node| node.is_selected() == Some(true))
        .collect();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].label(), Some(expected.as_str()));
    assert_eq!(selected[0].row_index(), Some(3));
    assert_eq!(selected[0].column_index(), Some(1));
}
