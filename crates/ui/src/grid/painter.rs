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
    delegate::{ARROW_WIDTH, CellView, GridDelegate, RowChange},
    view::GridView,
};
use crate::{
    colors::Palette,
    look::{self, ValueColors},
    state::{GridLayout, GridSelection},
};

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
    pub(super) row_height: Pixels,
}

impl Geometry {
    fn is_filled(&self) -> bool {
        let height = self.viewport.size.height;
        height > px(0.) && height <= self.row_height * self.rows as f32
    }

    /// Where a line of text starts so that it sits in the middle of its row.
    pub(super) fn text_offset(&self, line_height: Pixels) -> Pixels {
        ((self.row_height - line_height) / 2.).floor()
    }

    pub(super) fn row_top(&self, row: usize) -> Pixels {
        self.origin.y + px(self.layout.row_top(row))
    }

    /// A row across the viewport, its bottom line included.
    fn row_bounds(&self, row: usize) -> Bounds<Pixels> {
        Bounds::new(
            point(self.viewport.left(), self.row_top(row)),
            size(self.viewport.size.width, self.row_height),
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
            size(px(self.layout.column_width(column)), self.row_height - line),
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
    /// A line that fits where it goes.
    pub(super) fn new(shaped: ShapedLine, origin: gpui::Point<Pixels>, height: Pixels) -> Self {
        Self {
            shaped,
            origin,
            height,
            clip: None,
        }
    }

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
    palette: Palette,
    value_colors: ValueColors,
}

impl<'a> Painter<'a> {
    pub(super) fn new(
        view: &'a GridView,
        geometry: &'a Geometry,
        window: &Window,
        cx: &App,
    ) -> Self {
        // @NOTE: as for any element, hovering ends when the keyboard is used.
        let hovered = view
            .hovered_row
            .filter(|_| !window.last_input_was_keyboard());
        Self {
            view,
            delegate: &view.delegate,
            geometry,
            hovered,
            palette: Palette::of(cx),
            value_colors: look::current(cx).value_colors,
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
        let change = self.delegate.row_change(self.delegate.row_ref(row, cx), cx);
        let bounds = self.geometry.row_bounds(row);
        if let Some(color) = self.row_background(row, change, cx) {
            frame.backgrounds.push((bounds, color));
        }
        let bordered = !real || self.geometry.has_border(row, self.is_row_selected(row));
        if bordered {
            let line = Bounds::new(
                point(bounds.left(), bounds.bottom() - px(1.)),
                size(bounds.size.width, px(1.)),
            );
            frame.row_borders.push((line, cx.theme().table_row_border));
        }
        if !real {
            return;
        }
        for column in columns {
            if self.delegate.column(column).hidden {
                continue;
            }
            let cell = self.geometry.cell_bounds(row, column, bordered);
            self.cell(row, column, cell, frame, window, cx);
        }
    }

    /// One line at the right edge of each column in view, over the row colors. Weaker than
    /// the header's.
    pub(super) fn column_lines(&self, columns: Range<usize>, frame: &mut Frame, cx: &App) {
        let layout = &self.geometry.layout;
        let viewport = self.geometry.viewport;
        let color: Background = cx.theme().border.into();
        let shown = columns.filter(|column| !self.delegate.column(*column).hidden);
        frame.marks.extend(shown.map(|column| {
            let right = layout.column_left(column) + layout.column_width(column);
            let line = Bounds::new(
                point(self.geometry.origin.x + px(right - 1.), viewport.top()),
                size(px(1.), viewport.size.height),
            );
            (line, color)
        }));
    }

    fn is_row_selected(&self, row: usize) -> bool {
        let selection = &self.view.selection;
        matches!(selection, GridSelection::Rows { .. }) && selection.contains(row, 0)
    }

    fn row_background(
        &self,
        row: usize,
        change: Option<RowChange>,
        cx: &App,
    ) -> Option<Background> {
        let theme = cx.theme();
        if row < self.geometry.rows && self.hovered == Some(row) {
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
            let bar = Bounds::new(
                point(
                    bounds.left() + padding.left,
                    (bounds.top() + (bounds.size.height - px(8.)) / 2.).round(),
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
            // @NOTE: muted text is too faint over the mark of a staged value.
            if !edited {
                color = theme.muted_foreground;
            }
        } else if !edited && change.is_none() {
            // @NOTE: a staged row or cell has a tint of its own to say so.
            let kind = self.delegate.column(column).kind;
            color = self.palette.value(kind, self.value_colors).unwrap_or(color);
        }
        let deleted = change == Some(RowChange::Deleted);
        if deleted {
            color = theme.danger;
        }
        let numeric = self.delegate.column(column).numeric;
        let text_top = bounds.top() + self.geometry.text_offset(window.line_height());
        let linked = self.delegate.column(column).linked;
        let arrow = linked && self.shows_arrow(row, column, cx);
        // @NOTE: numbers of a key column keep the room free always, or they would move as
        // the pointer passes.
        let mut room = bounds;
        if arrow || (linked && numeric) {
            room.size.width -= px(ARROW_WIDTH);
        }
        let mut line = shape(
            value.text,
            room,
            numeric,
            deleted,
            font.clone(),
            color,
            window,
        );
        line.origin.y = text_top;
        frame.lines.push(line);
        if arrow {
            let on_it = self.view.over_arrow && self.view.hovered_cell == Some((row, column));
            let color = if on_it {
                theme.primary
            } else {
                theme.muted_foreground
            };
            let area = Bounds::new(
                point(bounds.right() - px(ARROW_WIDTH), bounds.top()),
                size(px(ARROW_WIDTH), bounds.size.height),
            );
            let mut glyph = shape("→".into(), area, false, false, font, color, window);
            glyph.origin = point(
                area.left() + ((area.size.width - glyph.shaped.width) / 2.).floor(),
                text_top,
            );
            glyph.clip = None;
            frame.lines.push(glyph);
        }
    }

    /// Only the cell under the pointer and the active one are ever asked.
    fn shows_arrow(&self, row: usize, column: usize, cx: &App) -> bool {
        let hovered = self.hovered.is_some() && self.view.hovered_cell == Some((row, column));
        let active = self.view.selection.active() == Some((row, column));
        (hovered || active) && self.delegate.has_arrow(row, column, cx)
    }

    /// One fill per range in view and the outline of the active cell, over the row colors.
    pub(super) fn selection(
        &self,
        rows: Range<usize>,
        columns: Range<usize>,
        frame: &mut Frame,
        cx: &App,
    ) {
        let theme = cx.theme();
        let fill: Background = if theme.list.active_highlight {
            theme.tokens.table_active.into()
        } else {
            theme.tokens.accent.into()
        };
        let rows = rows.start.min(self.geometry.rows)..rows.end.min(self.geometry.rows);
        let selection = &self.view.selection;
        let filled = filled_areas(selection, self.geometry, rows.clone(), columns.clone());
        frame
            .backgrounds
            .extend(filled.into_iter().map(|area| (area, fill)));
        let active = selection
            .active()
            .filter(|(row, column)| rows.contains(row) && columns.contains(column));
        if let Some((row, column)) = active {
            let bordered = self.geometry.has_border(row, self.is_row_selected(row));
            frame.selected.push((
                self.geometry.cell_bounds(row, column, bordered),
                transparent_black().into(),
                theme.table_active_border,
            ));
        }
    }

    /// The field of the cell being edited, when that cell is in view.
    pub(super) fn editor(
        &self,
        columns: Range<usize>,
        line_height: Pixels,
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
        let bordered = self.geometry.has_border(row, self.is_row_selected(row));
        let cell = self.geometry.cell_bounds(row, column, bordered);
        let numeric = self.delegate.column(column).numeric;
        let element = div()
            .w(cell.size.width)
            .h(cell.size.height)
            .overflow_hidden()
            .whitespace_nowrap()
            .table_cell_size(Size::default())
            .pt(self.geometry.text_offset(line_height))
            .pb_0()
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

/// What the selection covers of the rows and columns in view.
fn filled_areas(
    selection: &GridSelection,
    geometry: &Geometry,
    rows: Range<usize>,
    columns: Range<usize>,
) -> Vec<Bounds<Pixels>> {
    if rows.is_empty() {
        return Vec::new();
    }
    let across = |rows: Range<usize>| {
        Bounds::from_corners(
            point(geometry.viewport.left(), geometry.row_top(rows.start)),
            point(geometry.viewport.right(), geometry.row_top(rows.end)),
        )
    };
    let block = |rows: Range<usize>, columns: Range<usize>| {
        let first = geometry.cell_bounds(rows.start, columns.start, false);
        let last = geometry.cell_bounds(rows.end - 1, columns.end - 1, false);
        Bounds::from_corners(first.origin, last.bottom_right())
    };
    match selection {
        GridSelection::None => Vec::new(),
        GridSelection::All { .. } => vec![across(rows)],
        GridSelection::Cells { anchor, active } => {
            let row_span = anchor.0.min(active.0)..anchor.0.max(active.0) + 1;
            let column_span = anchor.1.min(active.1)..anchor.1.max(active.1) + 1;
            let shown_rows = overlap(&row_span, &rows);
            let shown_columns = overlap(&column_span, &columns);
            let shown = !shown_rows.is_empty() && !shown_columns.is_empty();
            shown
                .then(|| block(shown_rows, shown_columns))
                .into_iter()
                .collect()
        }
        GridSelection::Rows { ranges, .. } => in_view(ranges, rows).map(across).collect(),
        GridSelection::Columns { ranges, .. } => in_view(ranges, columns)
            .map(|shown| block(rows.clone(), shown))
            .collect(),
    }
}

fn overlap(range: &Range<usize>, view: &Range<usize>) -> Range<usize> {
    range.start.max(view.start)..range.end.min(view.end)
}

/// The parts of sorted ranges that are in view, found without walking the ones before.
fn in_view(ranges: &[Range<usize>], view: Range<usize>) -> impl Iterator<Item = Range<usize>> {
    let first = ranges.partition_point(|range| range.end <= view.start);
    ranges[first..]
        .iter()
        .take_while(move |range| range.start < view.end)
        .map(move |range| overlap(range, &view))
        .filter(|range| !range.is_empty())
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
        origin: point(start, cell.top()),
        height: window.line_height(),
        clip: (!fits).then_some(cell),
        shaped,
    }
}
