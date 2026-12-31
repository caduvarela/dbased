//! What the grid shows of its own scrolling: scrollbars wherever content is hidden, and a
//! header that never leaves its columns (docs/PROJECT.md 21.3).

use std::time::Duration;

use gpui::{
    Bounds, Pixels, PlatformInput, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    point, px, size,
};

use super::grid::{Grid, column_width, grid, row_height, scroll_to, users};
use super::{launch_on, run_script, settle};
use dbased_commands::fake::FakeCore;

/// Wider than any thumb, so a quad this thin along an edge belongs to a scrollbar.
const BAR: f32 = 16.0;

/// Long enough for anything that fades out to have left.
pub(super) fn rest(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_secs(10));
    cx.run_until_parked();
    while cx.update(|window, cx| window.simulate_next_frame(cx)) > 0 {
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.run_until_parked();
    }
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

/// Whether a thumb is painted inside `strip`, the edge of the grid a scrollbar lives on.
pub(super) fn has_thumb(strip: Bounds<Pixels>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().iter().any(|quad| {
            let left = quad.bounds.origin.x.0 / scale;
            let top = quad.bounds.origin.y.0 / scale;
            let width = quad.bounds.size.width.0 / scale;
            let height = quad.bounds.size.height.0 / scale;
            let inside = left >= f32::from(strip.left())
                && top >= f32::from(strip.top())
                && left + width <= f32::from(strip.right())
                && top + height <= f32::from(strip.bottom());
            let thumb = width.min(height) >= 3.0 && width.max(height) >= 16.0;
            let lengthy =
                width.max(height) < f32::from(strip.size.width.max(strip.size.height)) - 1.0;
            let painted = quad
                .background
                .as_solid()
                .is_some_and(|color| color.a > 0.0);
            inside && thumb && lengthy && painted
        })
    })
}

fn strips(grid: &Grid, cx: &mut VisualTestContext) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let viewport = grid.read_with(cx, |grid, cx| grid.viewport(cx));
    let outer = cx.debug_bounds("grid-table").expect("the grid");
    let below = Bounds::from_corners(
        point(viewport.left(), outer.bottom() - px(BAR)),
        point(viewport.right(), outer.bottom()),
    );
    let beside = Bounds::from_corners(
        point(outer.right() - px(BAR), viewport.top()),
        point(outer.right(), viewport.bottom()),
    );
    (below, beside)
}

#[gpui::test]
fn scrollbars_stay_while_content_is_hidden(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    rest(cx);

    let (below, beside) = strips(&grid, cx);

    assert!(has_thumb(below, cx), "horizontal, in {below:?}");
    assert!(has_thumb(beside, cx), "vertical, in {beside:?}");
}

#[gpui::test]
fn a_grid_that_fits_has_no_scrollbar(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    cx.simulate_resize(size(px(1200.), px(900.)));
    run_script(&workspace, "select 2 2", cx);
    let grid = super::grid::result_grid(&workspace, cx);
    rest(cx);

    let (below, beside) = strips(&grid, cx);

    assert!(!has_thumb(below, cx));
    assert!(!has_thumb(beside, cx));
}

/// Where a column's header is, and where the column under it is drawn.
fn lefts(grid: &Grid, column: usize, cx: &mut VisualTestContext) -> (Pixels, Pixels) {
    let selector: &'static str = Box::leak(format!("column-header-{column}").into_boxed_str());
    let header = cx.debug_bounds(selector).expect("the header");
    let cell = super::grid::cell_origin(grid, 0, column, cx);
    (header.left(), cell.x)
}

fn pull(grid: &Grid, delta: f32, cx: &mut VisualTestContext) {
    let position = grid.read_with(cx, |grid, cx| grid.viewport(cx).center());
    let event = ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(delta), px(0.))),
        ..Default::default()
    };
    // @NOTE: drawn once, as the frame the user sees next. A second redraw would hide a
    // header built from an offset the body had not yet limited.
    cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::Scroll(event), cx);
        window.draw(cx).clear(cx);
    });
}

#[gpui::test]
fn the_header_stays_on_its_columns_when_pulled_past_an_end(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    let last = grid.read_with(cx, |grid, cx| grid.delegate(cx).columns_count()) - 1;
    scroll_to(&grid, 0, last, cx);
    pull(&grid, -500., cx);
    let at_end = grid.read_with(cx, |grid, cx| grid.scroll_position(cx));

    pull(&grid, -40., cx);

    let (header, cell) = lefts(&grid, last, cx);
    assert_eq!(header, cell, "past the right end");
    assert_eq!(
        grid.read_with(cx, |grid, cx| grid.scroll_position(cx)),
        at_end
    );
    pull(&grid, 5000., cx);
    let (header, cell) = lefts(&grid, 0, cx);
    assert_eq!(header, cell, "past the left end");
}

#[gpui::test]
fn the_last_cell_is_clear_of_the_scrollbars(cx: &mut TestAppContext) {
    let (_workspace, panel, _, cx) = users(cx);
    let grid = grid(&panel, cx);
    let (rows, columns) = grid.read_with(cx, |grid, cx| {
        let delegate = grid.delegate(cx);
        (delegate.rows_count(cx), delegate.columns_count())
    });

    grid.update(cx, |grid, cx| {
        grid.set_selected_cell(rows - 1, columns - 1, cx);
    });
    settle(cx);

    let cell = super::grid::cell_origin(&grid, rows - 1, columns - 1, cx);
    let end = cell + point(column_width(&grid, columns - 1, cx), row_height());
    let outer = cx.debug_bounds("grid-table").expect("the grid");
    assert!(end.x <= outer.right() - px(BAR), "{end:?} in {outer:?}");
    assert!(end.y <= outer.bottom() - px(BAR), "{end:?} in {outer:?}");
}

#[gpui::test]
fn a_result_starts_where_the_empty_results_did(cx: &mut TestAppContext) {
    let (workspace, _, cx) = launch_on(FakeCore::new(), cx);
    let empty = cx.debug_bounds("results-placeholder").expect("no result");

    run_script(&workspace, "select 2 2", cx);
    let _ = super::grid::result_grid(&workspace, cx);
    rest(cx);

    let result = cx.debug_bounds("grid-table").expect("the grid");
    assert_eq!(empty.top(), result.top());
    assert_eq!(empty.bottom(), result.bottom());
}
