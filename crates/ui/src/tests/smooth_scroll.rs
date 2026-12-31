//! Interaction tests of animated wheel scrolling over the real grid and tree. Frames are
//! delivered by hand, with the test clock moved by one frame each.

use std::time::Duration;

use gpui::{
    Entity, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};

use super::{browse_ids, grid_rows, launch, open_public, open_with_enter, panel, run_script};
use crate::{browse_panel::BrowsePanel, grid::Grid as DataGrid, workspace::Workspace};

const FRAME: Duration = Duration::from_millis(16);

type Grid = Entity<DataGrid>;

/// Opens `public.users` in a window small enough for its grid to scroll both ways.
fn users(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    Entity<BrowsePanel>,
    &mut VisualTestContext,
) {
    let (workspace, cx) = launch(cx);
    cx.simulate_resize(size(px(800.), px(600.)));
    open_public(&workspace, cx);
    open_with_enter(&workspace, "users", cx);
    let browse = browse_ids(&workspace, cx)[0];
    let panel = panel(&workspace, browse, cx);
    (workspace, panel, cx)
}

fn grid(panel: &Entity<BrowsePanel>, cx: &mut VisualTestContext) -> Grid {
    panel.read_with(cx, |panel, _| panel.table().expect("a grid").clone())
}

fn offset(table: &Grid, cx: &mut VisualTestContext) -> Point<Pixels> {
    table.read_with(cx, |table, cx| table.scroll_position(cx))
}

fn center(table: &Grid, cx: &mut VisualTestContext) -> Point<Pixels> {
    table.read_with(cx, |table, cx| table.viewport(cx).center())
}

fn wheel(table: &Grid, delta: ScrollDelta, cx: &mut VisualTestContext) {
    let position = center(table, cx);
    cx.simulate_event(ScrollEvent {
        position,
        delta,
        ..Default::default()
    });
    cx.run_until_parked();
}

/// One notch of a wheel as Linux reports it.
fn notch_down(table: &Grid, cx: &mut VisualTestContext) {
    wheel(table, ScrollDelta::Lines(point(0., -3.)), cx);
}

/// Delivers one frame. Returns whether anything was waiting for it.
fn frame(cx: &mut VisualTestContext) -> bool {
    cx.executor().advance_clock(FRAME);
    let callbacks = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    callbacks > 0
}

/// Delivers frames until none is asked for, and returns how many there were.
fn run_frames(cx: &mut VisualTestContext) -> u32 {
    let mut frames = 0;
    while frame(cx) && frames < 200 {
        frames += 1;
    }
    frames
}

fn notch_height(cx: &mut VisualTestContext) -> Pixels {
    cx.update(|window, _| window.line_height() * 3.)
}

#[gpui::test]
fn a_notch_moves_over_several_frames_and_then_rests(cx: &mut TestAppContext) {
    let (_workspace, panel, cx) = users(cx);
    let table = grid(&panel, cx);
    run_frames(cx);

    notch_down(&table, cx);
    assert_eq!(offset(&table, cx).y, px(0.));
    assert!(frame(cx));
    let first = -offset(&table, cx).y;
    let height = notch_height(cx);
    assert!(first > px(0.) && first < height, "{first:?} of {height:?}");

    let frames = run_frames(cx);

    assert!(frames > 3, "{frames}");
    assert_eq!(-offset(&table, cx).y, height);
    assert!(!frame(cx));
}

#[gpui::test]
fn notches_during_the_motion_add_up(cx: &mut TestAppContext) {
    let (_workspace, panel, cx) = users(cx);
    let table = grid(&panel, cx);

    notch_down(&table, cx);
    frame(cx);
    notch_down(&table, cx);
    notch_down(&table, cx);
    run_frames(cx);

    let height = notch_height(cx);
    assert!((-offset(&table, cx).y - height * 3.).abs() < px(0.1));
}

#[gpui::test]
fn a_notch_against_the_end_starts_nothing(cx: &mut TestAppContext) {
    let (_workspace, panel, cx) = users(cx);
    let table = grid(&panel, cx);
    run_frames(cx);

    wheel(&table, ScrollDelta::Lines(point(0., 3.)), cx);

    // @NOTE: asked of the motion itself: the library's scrollbar asks for frames to show up.
    assert!(!panel.read_with(cx, |panel, _| panel.is_wheel_moving()));
    run_frames(cx);
    assert_eq!(offset(&table, cx).y, px(0.));
}

#[gpui::test]
fn a_sideways_notch_is_animated_and_clamped(cx: &mut TestAppContext) {
    let (_workspace, panel, cx) = users(cx);
    let table = grid(&panel, cx);

    wheel(&table, ScrollDelta::Lines(point(-3., 0.)), cx);
    assert_eq!(offset(&table, cx).x, px(0.));
    frame(cx);
    assert!(offset(&table, cx).x < px(0.));
    for _ in 0..100 {
        wheel(&table, ScrollDelta::Lines(point(-3., 0.)), cx);
    }
    run_frames(cx);

    let hidden = table.read_with(cx, |table, cx| table.hidden_width(cx));
    assert!(hidden > px(0.));
    assert!((offset(&table, cx).x + hidden).abs() < px(1.));
    assert_eq!(offset(&table, cx).y, px(0.));
}

#[gpui::test]
fn a_touchpad_moves_at_once_and_stops_the_animation(cx: &mut TestAppContext) {
    let (_workspace, panel, cx) = users(cx);
    let table = grid(&panel, cx);

    for delta in [
        ScrollDelta::Pixels(point(px(0.), px(-10.))),
        ScrollDelta::Lines(point(0., -0.25)),
    ] {
        notch_down(&table, cx);
        frame(cx);
        let before = offset(&table, cx).y;

        wheel(&table, delta, cx);
        let after = offset(&table, cx).y;
        assert!(after < before);
        run_frames(cx);

        assert_eq!(offset(&table, cx).y, after);
    }
}

#[gpui::test]
fn a_key_a_click_and_a_scroll_to_a_row_each_stop_the_animation(cx: &mut TestAppContext) {
    let (_workspace, panel, cx) = users(cx);
    let table = grid(&panel, cx);

    notch_down(&table, cx);
    frame(cx);
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    let after_key = offset(&table, cx).y;
    run_frames(cx);
    assert_eq!(offset(&table, cx).y, after_key);

    notch_down(&table, cx);
    frame(cx);
    let position = center(&table, cx);
    cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    let after_click = offset(&table, cx).y;
    run_frames(cx);
    assert_eq!(offset(&table, cx).y, after_click);

    notch_down(&table, cx);
    frame(cx);
    table.update(cx, |table, cx| table.scroll_to_row(100, cx));
    cx.run_until_parked();
    let at_row = offset(&table, cx).y;
    run_frames(cx);
    assert_eq!(offset(&table, cx).y, at_row);
}

#[gpui::test]
fn scrolling_to_the_end_by_wheel_loads_more_rows(cx: &mut TestAppContext) {
    let (_workspace, panel, cx) = users(cx);
    let table = grid(&panel, cx);
    assert_eq!(grid_rows(&panel, cx), 200);

    for _ in 0..200 {
        notch_down(&table, cx);
        frame(cx);
    }
    run_frames(cx);

    assert!(grid_rows(&panel, cx) > 200);
}

#[gpui::test]
fn a_query_result_scrolls_the_same_way(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    run_script(&workspace, "select 1000", cx);
    let table = workspace.read_with(cx, |workspace, cx| {
        let tab = workspace.state().read(cx).tabs.active_id()?;
        let results = &workspace.state().read(cx).tabs.get(tab)?.results;
        let panel = workspace.result_panel(*results.first()?, cx)?;
        panel.read(cx).table().cloned()
    });
    let table = table.expect("a result grid");

    notch_down(&table, cx);
    frame(cx);
    run_frames(cx);

    assert_eq!(-offset(&table, cx).y, notch_height(cx));
}

#[gpui::test]
fn the_explorer_tree_scrolls_the_same_way(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    cx.simulate_resize(size(px(800.), px(160.)));
    open_public(&workspace, cx);
    let tree = workspace.read_with(cx, |workspace, cx| {
        workspace.explorer().read(cx).tree().clone()
    });
    let handle = tree.read_with(cx, |tree, _| {
        tree.scroll_handle().0.borrow().base_handle.clone()
    });
    let start = handle.offset().y;

    cx.simulate_event(ScrollEvent {
        position: handle.bounds().center(),
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    });
    assert_eq!(handle.offset().y, start);
    assert!(frame(cx));
    assert!(handle.offset().y < start);
}

/// Where a row of the search box's list is, if it is drawn.
fn row_top(cx: &mut VisualTestContext) -> Option<Pixels> {
    cx.debug_bounds("search-row-6").map(|bounds| bounds.top())
}

/// Opens the command list and turns the wheel one notch over it.
fn notch_over_the_commands(cx: &mut VisualTestContext) -> Pixels {
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    run_frames(cx);
    let row = cx.debug_bounds("search-row-6").expect("the sixth row");
    // @NOTE: a pointer that moved, so that nothing shields the rows.
    cx.simulate_mouse_move(row.center(), None, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_event(ScrollEvent {
        position: row.center(),
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    });
    cx.run_until_parked();
    row.top()
}

#[gpui::test]
fn the_search_list_eases_a_notch_as_the_grids_do(cx: &mut TestAppContext) {
    let (_workspace, cx) = launch(cx);
    let before = notch_over_the_commands(cx);
    assert_eq!(row_top(cx), Some(before));

    assert!(frame(cx));
    let first = row_top(cx).expect("still drawn");
    assert!(first < before, "{first:?} from {before:?}");
    assert!(run_frames(cx) > 1);

    let rested = row_top(cx).expect("still drawn");
    assert!(rested < first);
    let moved = f32::from(before - rested);
    let notch = f32::from(notch_height(cx));
    assert!((moved - notch).abs() <= 2.0, "{moved} of {notch}");
}

#[gpui::test]
fn reduced_motion_lets_the_search_list_jump(cx: &mut TestAppContext) {
    let (_workspace, cx) = launch(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));

    let before = notch_over_the_commands(cx);

    let after = row_top(cx).expect("still drawn");
    assert!(after < before);
    run_frames(cx);
    assert_eq!(row_top(cx), Some(after));
}
