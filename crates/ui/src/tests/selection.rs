//! Selecting ranges with the pointer and the keys (docs/PROJECT.md 22.2, 22.9), by position and
//! with the real keymap over `FakeCore`.

use std::time::{Duration, Instant};

use dbased_commands::{Command, CopyFormat};
use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px};

use super::{
    Sent, browse_ids, commands,
    grid::{
        Grid, cell_center, click, double_click, grid, is_editing, resize_handle, row_height, users,
    },
    grid_copy::{clipboard, copies, header_center, keys, result_of, set_clipboard},
    settle,
};
use crate::{state::GridSelection, workspace::Workspace};

fn selection(grid: &Grid, cx: &mut VisualTestContext) -> GridSelection {
    grid.read_with(cx, |grid, cx| grid.selection(cx))
}

fn cells(anchor: (usize, usize), active: (usize, usize)) -> GridSelection {
    GridSelection::Cells { anchor, active }
}

fn row_ranges(grid: &Grid, cx: &mut VisualTestContext) -> Vec<(usize, usize)> {
    let selection = selection(grid, cx);
    let GridSelection::Rows { ranges, .. } = selection else {
        panic!("not rows: {selection:?}");
    };
    ranges.iter().map(|rows| (rows.start, rows.end)).collect()
}

/// The middle of the number of a row.
fn row_number(grid: &Grid, row: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
    let left = grid.read_with(cx, |grid, cx| grid.viewport(cx).left());
    let width = grid.read_with(cx, |grid, cx| grid.gutter_width(cx));
    point(left + width / 2., cell_center(grid, row, 0, cx).y)
}

fn press(position: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::none());
}

fn drag_to(position: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(position, Some(MouseButton::Left), Modifiers::none());
}

fn release(position: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::none());
    settle(cx);
}

fn drag(from: Point<Pixels>, to: Point<Pixels>, cx: &mut VisualTestContext) {
    press(from, cx);
    drag_to(to, cx);
    release(to, cx);
}

fn click_with(position: Point<Pixels>, modifiers: Modifiers, cx: &mut VisualTestContext) {
    cx.simulate_click(position, modifiers);
    settle(cx);
}

fn forget(sent: &Sent) {
    sent.lock().expect("the log").clear();
}

fn notice(workspace: &gpui::Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).notice.clone()
    })
}

#[gpui::test]
fn a_drag_selects_a_block_which_ctrl_c_copies_as_text(cx: &mut TestAppContext) {
    let (_workspace, grid, sent, cx) = result_of("select 40 3", cx);
    let from = cell_center(&grid, 1, 0, cx);
    let to = cell_center(&grid, 3, 1, cx);

    drag(from, to, cx);
    keys("ctrl-c", cx);

    assert_eq!(selection(&grid, cx), cells((1, 0), (3, 1)));
    let copies = copies(&sent);
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].1, CopyFormat::Text);
    assert_eq!(copies[0].2, [(1, 4)]);
    assert_eq!(copies[0].3, [0, 1]);

    press(from, cx);
    drag_to(to, cx);
    drag_to(from, cx);
    release(from, cx);
    assert_eq!(selection(&grid, cx), cells((1, 0), (1, 0)));
}

#[gpui::test]
fn ctrl_a_on_millions_of_rows_fetches_nothing(cx: &mut TestAppContext) {
    let (_workspace, grid, sent, cx) = result_of("select 5000000", cx);
    click(cell_center(&grid, 1, 0, cx), cx);
    forget(&sent);
    set_clipboard("kept", cx);

    keys("ctrl-a", cx);

    assert!(matches!(selection(&grid, cx), GridSelection::All { .. }));
    assert!(commands(&sent).is_empty());
    keys("ctrl-c", cx);
    assert!(cx.debug_bounds("copy-notice").is_some());
    assert_eq!(clipboard(cx).as_deref(), Some("kept"));
}

#[gpui::test]
fn ctrl_on_row_numbers_adds_and_takes_rows_out(cx: &mut TestAppContext) {
    let (_workspace, grid, _, cx) = result_of("select 40 2", cx);

    for row in [1, 3, 4] {
        let number = row_number(&grid, row, cx);
        click_with(number, Modifiers::control(), cx);
    }
    assert_eq!(row_ranges(&grid, cx), [(1, 2), (3, 5)]);

    let number = row_number(&grid, 3, cx);
    click_with(number, Modifiers::control(), cx);
    assert_eq!(row_ranges(&grid, cx), [(1, 2), (4, 5)]);
}

#[gpui::test]
fn headers_and_the_corner_select_columns_and_everything(cx: &mut TestAppContext) {
    let (_workspace, grid, _, cx) = result_of("select 40 3", cx);
    let first = header_center(&grid, 0, cx);
    let second = header_center(&grid, 1, cx);

    drag(first, second, cx);
    let GridSelection::Columns { ranges, .. } = selection(&grid, cx) else {
        panic!("not columns");
    };
    assert_eq!((ranges[0].start, ranges[0].end), (0, 2));

    let corner = cx.debug_bounds("grid-corner").expect("a corner").center();
    click(corner, cx);
    assert!(matches!(selection(&grid, cx), GridSelection::All { .. }));
}

#[gpui::test]
fn a_right_press_keeps_a_selection_it_lands_in(cx: &mut TestAppContext) {
    let (_workspace, grid, _, cx) = result_of("select 40 3", cx);
    let from = cell_center(&grid, 1, 0, cx);
    let to = cell_center(&grid, 3, 1, cx);
    drag(from, to, cx);

    let inside = cell_center(&grid, 2, 0, cx);
    cx.simulate_mouse_down(inside, MouseButton::Right, Modifiers::none());
    settle(cx);
    assert_eq!(selection(&grid, cx), cells((1, 0), (3, 1)));

    keys("escape", cx);
    let outside = cell_center(&grid, 6, 2, cx);
    cx.simulate_mouse_down(outside, MouseButton::Right, Modifiers::none());
    settle(cx);
    assert_eq!(selection(&grid, cx), cells((6, 2), (6, 2)));
}

/// Runs frames a tenth of a second apart, as a drag held past an edge would see them.
fn run_frames(count: usize, cx: &mut VisualTestContext) -> usize {
    let mut asked = 0;
    for _ in 0..count {
        cx.executor().advance_clock(Duration::from_millis(100));
        asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    asked
}

#[gpui::test]
fn a_drag_below_the_rows_scrolls_and_extends_until_released(cx: &mut TestAppContext) {
    let (_workspace, grid, _, cx) = result_of("select 500 2", cx);
    let from = cell_center(&grid, 0, 0, cx);
    let bottom = grid.read_with(cx, |grid, cx| grid.viewport(cx).bottom());
    let below = point(from.x, bottom + px(50.));

    press(from, cx);
    drag_to(below, cx);
    run_frames(10, cx);

    let scrolled = grid.read_with(cx, |grid, cx| grid.scroll_position(cx));
    assert!(scrolled.y < -row_height() * 5., "{scrolled:?}");
    let active = selection(&grid, cx).active().expect("an active cell");
    assert!(active.0 > 20, "{active:?}");

    cx.simulate_mouse_up(below, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let stopped = grid.read_with(cx, |grid, cx| grid.scroll_position(cx));
    run_frames(3, cx);
    let later = grid.read_with(cx, |grid, cx| grid.scroll_position(cx));
    assert_eq!(later, stopped);
    // @NOTE: the scrollbar fades by the real clock; after that nothing asks for frames.
    let deadline = Instant::now() + Duration::from_secs(20);
    while run_frames(1, cx) > 0 {
        assert!(Instant::now() < deadline, "the grid still asks for frames");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[gpui::test]
fn keys_over_an_open_field_act_on_its_text(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    double_click(cell_center(&grid, 2, 1, cx), cx);
    let before = selection(&grid, cx);

    for pressed in [
        "shift-space",
        "ctrl-a",
        "shift-left",
        "shift-down",
        "ctrl-shift-c",
    ] {
        keys(pressed, cx);
        assert_eq!(selection(&grid, cx), before, "{pressed}");
        assert!(is_editing(&panel, cx), "{pressed}");
    }
}

#[gpui::test]
fn a_copy_takes_the_staged_values_of_new_and_edited_rows(cx: &mut TestAppContext) {
    let (_workspace, panel, sent, cx) = users(cx);
    let grid = grid(&panel, cx);
    keys("alt-insert", cx);
    double_click(cell_center(&grid, 1, 1, cx), cx);
    cx.simulate_input("x");
    keys("enter", cx);
    click(cell_center(&grid, 2, 1, cx), cx);
    keys("alt-delete", cx);
    forget(&sent);
    let from = cell_center(&grid, 0, 0, cx);
    let to = cell_center(&grid, 2, 1, cx);

    drag(from, to, cx);
    keys("ctrl-c", cx);

    let staged = commands(&sent)
        .into_iter()
        .find_map(|command| match command {
            Command::CopyRows { selection, .. } => Some(selection.staged.len()),
            _ => None,
        });
    assert_eq!(staged, Some(2));
}

#[gpui::test]
fn delete_row_takes_every_selected_row(cx: &mut TestAppContext) {
    let (workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    let from = row_number(&grid, 1, cx);
    let to = row_number(&grid, 5, cx);
    drag(from, to, cx);

    keys("alt-delete", cx);

    let browse = browse_ids(&workspace, cx)[0];
    let staged = workspace.read_with(cx, |workspace, cx| {
        workspace.state().read(cx).staged_change_count(browse)
    });
    assert_eq!(staged, 5);
}

#[gpui::test]
fn set_null_on_two_cells_changes_neither_and_says_why(cx: &mut TestAppContext) {
    let (workspace, panel, sent, cx) = users(cx);
    let grid = grid(&panel, cx);
    let from = cell_center(&grid, 1, 1, cx);
    let to = cell_center(&grid, 2, 1, cx);
    drag(from, to, cx);
    forget(&sent);

    keys("ctrl-alt-n", cx);

    assert!(commands(&sent).is_empty());
    let said = notice(&workspace, cx);
    assert_eq!(said.as_deref(), Some("Select a single cell."));
}

#[gpui::test]
fn editing_a_larger_selection_edits_its_active_cell(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    let from = cell_center(&grid, 1, 1, cx);
    let to = cell_center(&grid, 2, 1, cx);
    drag(from, to, cx);

    keys("f2", cx);

    assert!(is_editing(&panel, cx));
    assert_eq!(selection(&grid, cx), cells((2, 1), (2, 1)));
}

#[gpui::test]
fn a_press_on_a_resize_handle_selects_nothing(cx: &mut TestAppContext) {
    let (_workspace, grid, _, cx) = result_of("select 40 3", cx);
    let handle = resize_handle(&grid, 0, cx);

    drag(handle, handle + point(px(30.), px(0.)), cx);

    assert_eq!(selection(&grid, cx), GridSelection::None);
}

#[gpui::test]
fn adding_a_row_leaves_one_cell_selected(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    let from = cell_center(&grid, 1, 0, cx);
    let to = cell_center(&grid, 4, 1, cx);
    drag(from, to, cx);

    keys("alt-insert", cx);

    let single = selection(&grid, cx).single_cell();
    assert_eq!(single.map(|cell| cell.0), Some(0));
}
