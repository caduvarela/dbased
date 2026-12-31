//! The row numbers, fixed at the left of a painted grid (docs/PROJECT.md 22.1), and the
//! corner above them.

use gpui::{
    App, Background, Bounds, Context, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, Pixels, SharedString, Styled as _, TextRun, Window, accesskit, div, point, px,
    size,
};
use gpui_component::{ActiveTheme as _, Size};

use super::{
    body::{AccessibleCell, Frame},
    delegate::RowChange,
    painter::{Geometry, Line},
    view::GridView,
};
use crate::state::{GridSelection, GridTarget, RowRef};

/// The column an accessible row header reports, which no cell has.
pub(super) const ROW_HEADER: usize = usize::MAX;

/// As wide as the number of the last loaded row.
pub(super) fn width(loaded_rows: u64, window: &Window) -> f32 {
    let text = SharedString::from(loaded_rows.max(1).to_string());
    let run = run(&text, window.text_style().color, window);
    let font_size = window.text_style().font_size.to_pixels(window.rem_size());
    let shaped = window
        .text_system()
        .shape_line(text, font_size, &[run], None);
    let padding = Size::default().table_cell_padding();
    f32::from(shaped.width + padding.left + padding.right).ceil()
}

fn run(text: &SharedString, color: gpui::Hsla, window: &Window) -> TextRun {
    TextRun {
        len: text.len(),
        font: window.text_style().font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// "+" on a new row, else the position among the loaded rows from 1.
fn label(row: RowRef) -> SharedString {
    match row {
        RowRef::New(_) => "+".into(),
        RowRef::Loaded(index) => (index + 1).to_string().into(),
    }
}

fn row_is_selected(selection: &GridSelection, row: usize) -> bool {
    match selection {
        GridSelection::None | GridSelection::Columns { .. } => false,
        GridSelection::Cells { anchor, active } => {
            (anchor.0.min(active.0)..=anchor.0.max(active.0)).contains(&row)
        }
        GridSelection::Rows { .. } => selection.contains(row, 0),
        GridSelection::All { .. } => true,
    }
}

/// Paints the gutter over whatever scrolled under it.
pub(super) fn paint(
    view: &GridView,
    geometry: &Geometry,
    rows: std::ops::Range<usize>,
    frame: &mut Frame,
    window: &mut Window,
    cx: &App,
) {
    let theme = cx.theme();
    let width = px(geometry.layout.gutter());
    let left = geometry.viewport.left();
    let whole = Bounds::new(
        point(left, geometry.viewport.top()),
        size(width, geometry.viewport.size.height),
    );
    frame.gutter.push((whole, theme.tokens.table.into()));
    frame.gutter.push((whole, theme.tokens.table_head.into()));
    let edge = Bounds::new(
        point(left + width - px(1.), whole.top()),
        size(px(1.), whole.size.height),
    );
    let font_size = window.text_style().font_size.to_pixels(window.rem_size());
    let padding = Size::default().table_cell_padding();
    for row in rows.start..rows.end.min(geometry.rows) {
        let bounds = Bounds::new(
            point(left, geometry.row_top(row)),
            size(width, geometry.row_height),
        );
        let row_ref = view.delegate.row_ref(row, cx);
        let selected = row_is_selected(&view.selection, row);
        let change = view.delegate.row_change(row_ref, cx);
        if let Some(tint) = tint(change, cx) {
            frame.gutter.push((bounds, tint));
        }
        if selected {
            frame
                .gutter
                .push((bounds, theme.tokens.table_active.into()));
        }
        let color = if selected {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let text = label(row_ref);
        let run = run(&text, color, window);
        let shaped = window
            .text_system()
            .shape_line(text, font_size, &[run], None);
        let origin = point(
            bounds.right() - padding.right - shaped.width,
            bounds.top() + geometry.text_offset(window.line_height()),
        );
        frame
            .gutter_lines
            .push(Line::new(shaped, origin, window.line_height()));
    }
    frame.gutter.push((edge, theme.table_row_border.into()));
}

fn tint(change: Option<RowChange>, cx: &App) -> Option<Background> {
    let theme = cx.theme();
    match change? {
        RowChange::New => Some(theme.success.opacity(0.14).into()),
        RowChange::Deleted => Some(theme.danger.opacity(0.10).into()),
        RowChange::Rejected => Some(theme.danger.opacity(0.16).into()),
    }
}

/// The row numbers in view, as row headers.
pub(super) fn accessible_rows(view: &GridView, cx: &App) -> Vec<AccessibleCell> {
    view.shown_rows
        .clone()
        .map(|row| {
            let mut node = accesskit::Node::new(accesskit::Role::RowHeader);
            node.set_label(label(view.delegate.row_ref(row, cx)).to_string());
            node.set_row_index(row + 1);
            node.set_selected(row_is_selected(&view.selection, row));
            AccessibleCell {
                row,
                column: ROW_HEADER,
                node,
            }
        })
        .collect()
}

/// Where each row header is, in window pixels.
pub(super) fn row_header_bounds(geometry: &Geometry, row: usize) -> Bounds<Pixels> {
    Bounds::new(
        point(geometry.viewport.left(), geometry.row_top(row)),
        size(px(geometry.layout.gutter()), geometry.row_height),
    )
}

/// The cell above the row numbers: everything loaded.
pub(super) fn corner(view: &GridView, cx: &mut Context<GridView>) -> impl IntoElement + use<> {
    let width = px(view.layout().gutter());
    div()
        .id("grid-corner")
        .debug_selector(|| "grid-corner".to_string())
        .absolute()
        .top_0()
        .left_0()
        .h_full()
        .w(width)
        .occlude()
        .bg(cx.theme().tokens.table_head)
        .border_r_1()
        .border_color(cx.theme().table_row_border)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|view, event: &MouseDownEvent, _, cx| {
                view.press(GridTarget::Corner, event.modifiers, event.position, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|view, event: &MouseDownEvent, _, cx| {
                view.right_press(GridTarget::Corner, event.position, cx);
            }),
        )
}
