//! What one frame of a painted grid shows: where the rows and columns are, the colors and the
//! text of the cells in view, and the field being edited.

use std::ops::Range;

use gpui::{
    AnyElement, App, Background, Bounds, ContentMask, FontStyle, Hsla, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Pixels, ShapedLine, SharedString, StrikethroughStyle,
    Styled as _, TextAlign, TextRun, Window, div, point, prelude::FluentBuilder as _, px, size,
    transparent_black,
};
use gpui_component::{ActiveTheme as _, Size, StyleSized as _, input::Textarea};

use super::{
    body::Frame,
    delegate::{CellView, GridDelegate, RowChange},
    view::{GridView, Outline, row_height},
};
use crate::state::GridLayout;

/// Where the rows and columns are in the window during one frame.
pub(super) struct Geometry {
    pub(super) layout: GridLayout,
    /// The visible area.
    pub(super) viewport: Bounds<Pixels>,
    /// Where the first row and column start, scrolled.
    pub(super) origin: gpui::Point<Pixels>,
    pub(super) rows: usize,
    /// Rows drawn below the last one so the stripes reach the bottom.
    pub(super) filler: usize,
}

impl Geometry {
    fn is_filled(&self) -> bool {
        let height = self.viewport.size.height;
        height > px(0.) && height <= row_height() * self.rows as f32
    }

    fn row_top(&self, row: usize) -> Pixels {
        self.origin.y + px(self.layout.row_top(row))
    }

    /// A row across the viewport, its bottom line included.
    fn row_bounds(&self, row: usize) -> Bounds<Pixels> {
        Bounds::new(
            point(self.viewport.left(), self.row_top(row)),
            size(self.viewport.size.width, row_height()),
        )
    }

    /// The last row of a filled grid has no line under it, unless it is selected.
    fn has_border(&self, row: usize, selected: bool) -> bool {
        selected || row + 1 != self.rows || !self.is_filled()
    }

    pub(super) fn cell_bounds(&self, row: usize, column: usize, bordered: bool) -> Bounds<Pixels> {
        let line = if bordered { px(1.) } else { px(0.) };
        Bounds::new(
            point(
                self.origin.x + px(self.layout.column_left(column)),
                self.row_top(row),
            ),
            size(px(self.layout.column_width(column)), row_height() - line),
        )
    }
}

/// One cell's text, placed.
pub(super) struct Line {
    shaped: ShapedLine,
    origin: gpui::Point<Pixels>,
    height: Pixels,
    /// Set when the text is wider than its cell.
    clip: Option<Bounds<Pixels>>,
}

impl Line {
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App) {
        let mut paint = |window: &mut Window| {
            // @NOTE: a glyph that cannot be rasterized is left out, as text elements do.
            _ = self
                .shaped
                .paint(self.origin, self.height, TextAlign::Left, None, window, cx);
        };
        match self.clip {
            Some(bounds) => window.with_content_mask(Some(ContentMask { bounds }), paint),
            None => paint(window),
        }
    }
}

/// Turns the rows in view into what gets painted.
pub(super) struct Painter<'a> {
    view: &'a GridView,
    delegate: &'a GridDelegate,
    geometry: &'a Geometry,
    hovered: Option<usize>,
}

impl<'a> Painter<'a> {
    pub(super) fn new(view: &'a GridView, geometry: &'a Geometry, window: &Window) -> Self {
        // @NOTE: as for any element, hovering ends when the keyboard is used.
        let hovered = view
            .hovered_row
            .filter(|_| !window.last_input_was_keyboard());
        Self {
            view,
            delegate: &view.delegate,
            geometry,
            hovered,
        }
    }

    pub(super) fn row(
        &self,
        row: usize,
        columns: Range<usize>,
        frame: &mut Frame,
        window: &mut Window,
        cx: &App,
    ) {
        let real = row < self.geometry.rows;
        let selected = real && self.view.selection.single_row() == Some(row);
        let change = self.delegate.row_change(self.delegate.row_ref(row, cx), cx);
        let bounds = self.geometry.row_bounds(row);
        if let Some(color) = self.row_background(row, change, selected, cx) {
            frame.backgrounds.push((bounds, color));
        }
        let outlined = self.view.outline == Some(Outline::Row(row));
        let bordered = !real || self.geometry.has_border(row, selected);
        if bordered && !outlined {
            let line = Bounds::new(
                point(bounds.left(), bounds.bottom() - px(1.)),
                size(bounds.size.width, px(1.)),
            );
            frame.row_borders.push((line, cx.theme().table_row_border));
        }
        if !real {
            return;
        }
        if outlined {
            let above = if row == 0 { px(0.) } else { px(1.) };
            let around = Bounds::new(
                point(bounds.left(), bounds.top() - above),
                size(bounds.size.width, bounds.size.height + above),
            );
            frame.row_outline = Some((around, cx.theme().selection));
        }
        for column in columns {
            let cell = self.geometry.cell_bounds(row, column, bordered);
            self.cell(row, column, cell, frame, window, cx);
        }
    }

    fn row_background(
        &self,
        row: usize,
        change: Option<RowChange>,
        selected: bool,
        cx: &App,
    ) -> Option<Background> {
        let theme = cx.theme();
        if selected {
            return Some(if theme.list.active_highlight {
                theme.tokens.table_active.into()
            } else {
                theme.tokens.accent.into()
            });
        }
        let outlined = self.view.outline == Some(Outline::Row(row));
        if row < self.geometry.rows && self.hovered == Some(row) && !outlined {
            return Some(theme.tokens.table_hover.into());
        }
        match change {
            Some(RowChange::New) => Some(theme.success.opacity(0.14).into()),
            Some(RowChange::Deleted) => Some(theme.danger.opacity(0.10).into()),
            Some(RowChange::Rejected) => Some(theme.danger.opacity(0.16).into()),
            None if !row.is_multiple_of(2) => Some(theme.tokens.table_even.into()),
            None => None,
        }
    }

    fn cell(
        &self,
        row: usize,
        column: usize,
        bounds: Bounds<Pixels>,
        frame: &mut Frame,
        window: &mut Window,
        cx: &App,
    ) {
        let theme = cx.theme();
        if self.view.selection.single_column() == Some(column) {
            frame
                .backgrounds
                .push((bounds, theme.tokens.table_active.into()));
        }
        let selected = self.view.selection.single_cell() == Some((row, column));
        if selected {
            frame.selected.push((
                bounds,
                theme.tokens.table_active.into(),
                theme.table_active_border,
            ));
        } else if self.view.outline == Some(Outline::Cell(row, column)) {
            frame.selected.push((
                bounds,
                transparent_black().into(),
                theme.table_active_border.opacity(0.5),
            ));
        }
        if self.delegate.editor_at(row, column).is_some() {
            return;
        }
        let CellView {
            value,
            change,
            edited,
        } = self.delegate.cell_view(row, column, cx);
        let padding = Size::default().table_cell_padding();
        let Some(value) = value else {
            let content = bounds.size.height - padding.top - padding.bottom;
            let bar = Bounds::new(
                point(
                    bounds.left() + padding.left,
                    (bounds.top() + padding.top + (content - px(8.)) / 2.).round(),
                ),
                size(px(48.), px(8.)),
            );
            frame
                .marks
                .push((bar.intersect(&bounds), theme.skeleton.into()));
            return;
        };
        if edited {
            frame
                .marks
                .push((bounds, theme.primary.opacity(0.28).into()));
        }
        if change == Some(RowChange::Rejected) && column == 0 {
            let bar = Bounds::new(bounds.origin, size(px(3.), bounds.size.height));
            frame.marks.push((bar, theme.danger.into()));
        }
        let text_style = window.text_style();
        let mut font = text_style.font();
        let mut color = text_style.color;
        if value.muted {
            font.style = FontStyle::Italic;
            color = theme.muted_foreground;
        }
        let deleted = change == Some(RowChange::Deleted);
        if deleted {
            color = theme.danger;
        }
        let numeric = self.delegate.column(column).numeric;
        frame.lines.push(shape(
            value.text, bounds, numeric, deleted, font, color, window,
        ));
    }

    /// The field of the cell being edited, when that cell is in view.
    pub(super) fn editor(
        &self,
        columns: Range<usize>,
        cx: &App,
    ) -> Option<(AnyElement, Bounds<Pixels>)> {
        let (row, column) = self.delegate.editing_cell()?;
        let offset = self.geometry.origin - self.geometry.viewport.origin;
        let rows = self.geometry.layout.visible_rows(
            f32::from(offset.y),
            f32::from(self.geometry.viewport.size.height),
            self.geometry.rows,
        );
        if !rows.contains(&row) || !columns.contains(&column) {
            return None;
        }
        let input = self.delegate.editor_at(row, column)?;
        let selected = self.view.selection.single_row() == Some(row);
        let bordered = self.geometry.has_border(row, selected);
        let cell = self.geometry.cell_bounds(row, column, bordered);
        let numeric = self.delegate.column(column).numeric;
        let element = div()
            .w(cell.size.width)
            .h(cell.size.height)
            .overflow_hidden()
            .whitespace_nowrap()
            .table_cell_size(Size::default())
            .when(numeric, |this| this.text_right())
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .debug_selector(|| "cell-editor".to_string())
                    .size_full()
                    .child(Textarea::new(input).appearance(false).bordered(false)),
            )
            .into_any_element();
        Some((element, cell))
    }
}

/// One line of text placed in its cell as the library's table places it.
fn shape(
    text: SharedString,
    cell: Bounds<Pixels>,
    numeric: bool,
    struck: bool,
    font: gpui::Font,
    color: Hsla,
    window: &mut Window,
) -> Line {
    let padding = Size::default().table_cell_padding();
    let font_size = window.text_style().font_size.to_pixels(window.rem_size());
    let run = TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: struck.then(|| StrikethroughStyle {
            thickness: px(1.),
            color: Some(color),
        }),
    };
    let shaped = window
        .text_system()
        .shape_line(text, font_size, &[run], None);
    let start = if numeric {
        cell.right() - padding.right - shaped.width
    } else {
        cell.left() + padding.left
    };
    let fits = start >= cell.left() && start + shaped.width <= cell.right();
    Line {
        origin: point(start, cell.top() + padding.top),
        height: window.line_height(),
        clip: (!fits).then_some(cell),
        shaped,
    }
}
