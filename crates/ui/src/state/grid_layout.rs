//! Where the cells of a painted grid are (docs/PROJECT.md 21.3). Lengths are logical pixels;
//! "content" positions are measured from the first row and column, scrolled or not.

use std::ops::Range;

/// Rows of one height and columns of their own widths, after a gutter that does not scroll
/// sideways.
#[derive(Debug, Clone, PartialEq)]
pub struct GridLayout {
    row_height: f32,
    gutter: f32,
    /// Where each column starts, and after the last one, where they end.
    starts: Vec<f32>,
}

/// What lies under a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridHit {
    Cell(usize, usize),
    /// A row, beside its columns.
    Row(usize),
    Outside,
}

/// Where a row lands when it has to be scrolled into view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAlign {
    Top,
    Center,
}

impl GridLayout {
    pub fn new(row_height: f32, gutter: f32, widths: &[f32]) -> Self {
        let mut end = gutter;
        let mut starts = Vec::with_capacity(widths.len() + 1);
        starts.push(end);
        for width in widths {
            end += width;
            starts.push(end);
        }
        Self {
            row_height,
            gutter,
            starts,
        }
    }

    /// How wide the row numbers are.
    pub fn gutter(&self) -> f32 {
        self.gutter
    }

    pub fn column_count(&self) -> usize {
        self.starts.len() - 1
    }

    pub fn column_left(&self, column: usize) -> f32 {
        self.starts[column]
    }

    pub fn column_width(&self, column: usize) -> f32 {
        self.starts[column + 1] - self.starts[column]
    }

    /// The gutter and every column.
    pub fn content_width(&self) -> f32 {
        self.starts[self.column_count()]
    }

    pub fn content_height(&self, rows: usize) -> f32 {
        self.row_height * rows as f32
    }

    pub fn row_top(&self, row: usize) -> f32 {
        self.row_height * row as f32
    }

    /// The column that covers a content position.
    pub fn column_at(&self, x: f32) -> Option<usize> {
        if x < self.gutter || x >= self.content_width() {
            return None;
        }
        let starting_before = self.starts.partition_point(|start| *start <= x);
        Some(starting_before - 1)
    }

    /// What is under a point of the viewport, with the offsets the content is scrolled by.
    pub fn hit(&self, point: (f32, f32), offset: (f32, f32), rows: usize) -> GridHit {
        let y = point.1 - offset.1;
        if y < 0.0 || y >= self.content_height(rows) {
            return GridHit::Outside;
        }
        let row = ((y / self.row_height) as usize).min(rows.saturating_sub(1));
        // @NOTE: the gutter stays put, so a point over it is not scrolled.
        if point.0 < self.gutter {
            return GridHit::Row(row);
        }
        match self.column_at(point.0 - offset.0) {
            Some(column) => GridHit::Cell(row, column),
            None => GridHit::Row(row),
        }
    }

    /// The cell nearest to a point of a viewport of `size`, for a drag that left it.
    pub fn nearest(
        &self,
        point: (f32, f32),
        offset: (f32, f32),
        size: (f32, f32),
        rows: usize,
    ) -> Option<(usize, usize)> {
        let columns = self.column_count();
        if rows == 0 || columns == 0 {
            return None;
        }
        let y = point.1.clamp(0.0, (size.1 - 1.0).max(0.0)) - offset.1;
        let row = ((y.max(0.0) / self.row_height) as usize).min(rows - 1);
        let x = point.0.clamp(self.gutter, (size.0 - 1.0).max(self.gutter)) - offset.0;
        // @NOTE: past the end is the last column that takes room.
        let last = || {
            let shown = (0..columns)
                .rev()
                .find(|column| self.column_width(*column) > 0.0);
            shown.unwrap_or(columns - 1)
        };
        let column = self.column_at(x).unwrap_or_else(last);
        Some((row, column))
    }

    /// The rows that show in a viewport this high.
    pub fn visible_rows(&self, offset_y: f32, height: f32, rows: usize) -> Range<usize> {
        let top = (-offset_y).max(0.0);
        let first = ((top / self.row_height).floor() as usize).min(rows);
        let end = (((top + height) / self.row_height).ceil() as usize).min(rows);
        first..end.max(first)
    }

    /// The columns that show in a viewport this wide.
    pub fn visible_columns(&self, offset_x: f32, width: f32) -> Range<usize> {
        let left = (self.gutter - offset_x).max(self.gutter);
        let right = width - offset_x;
        let count = self.column_count();
        let ends = &self.starts[1..];
        let first = ends.partition_point(|end| *end <= left);
        let end = self.starts[..count].partition_point(|start| *start < right);
        first..end.max(first)
    }

    /// The vertical offset that shows `row`, unchanged when it already does.
    pub fn reveal_row(
        &self,
        row: usize,
        align: RowAlign,
        offset_y: f32,
        height: f32,
        rows: usize,
    ) -> f32 {
        let top = self.row_top(row);
        let bottom = top + self.row_height;
        let shown = top >= -offset_y && bottom <= height - offset_y;
        if shown {
            return offset_y;
        }
        let scrolled = match align {
            RowAlign::Top => top,
            RowAlign::Center => top + self.row_height / 2.0 - height / 2.0,
        };
        let hidden = (self.content_height(rows) - height).max(0.0);
        -scrolled.clamp(0.0, hidden)
    }

    /// The horizontal offset that shows `column`, by the nearest edge.
    pub fn reveal_column(&self, column: usize, offset_x: f32, width: f32) -> f32 {
        if column >= self.column_count() {
            return offset_x;
        }
        let left = self.starts[column];
        let right = self.starts[column + 1];
        if left + offset_x < self.gutter {
            return self.gutter - left;
        }
        if right + offset_x > width {
            return width - right;
        }
        offset_x
    }

    /// How many rows a page key moves over.
    pub fn page_rows(&self, height: f32) -> usize {
        ((height / self.row_height).floor() as usize).max(1)
    }
}

/// Pixels a second a drag scrolls, this far past an edge (docs/PROJECT.md 22.2).
pub fn edge_speed(past: f32) -> f32 {
    (past * 12.0).min(6000.0)
}

/// The column width that shows `content` whole: every part is rounded up to a whole device
/// pixel, since text even a fraction wider than its cell is cut.
pub fn fitted_width(content: f32, padding: (f32, f32), scale: f32) -> f32 {
    let device_pixels = |length: f32| (length * scale).ceil();
    let mut content_pixels = device_pixels(content);
    if content_pixels / scale < content {
        content_pixels += 1.0;
    }
    (content_pixels + device_pixels(padding.0) + device_pixels(padding.1)) / scale
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> GridLayout {
        GridLayout::new(32.0, 0.0, &[100.0, 50.0, 200.0])
    }

    #[test]
    fn the_cell_under_a_point_and_its_bounds_are_inverses() {
        for layout in [layout(), GridLayout::new(32.0, 40.0, &[70.0])] {
            for column in 0..layout.column_count() {
                for row in [0, 7, 99] {
                    let left = layout.column_left(column);
                    let top = layout.row_top(row);
                    let inside = [
                        (left, top),
                        (left + layout.column_width(column) - 0.5, top + 31.5),
                    ];
                    for point in inside {
                        let hit = layout.hit(point, (0.0, 0.0), 100);

                        assert_eq!(hit, GridHit::Cell(row, column), "{point:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn beside_the_columns_is_the_row_and_past_the_rows_is_nothing() {
        let layout = layout();

        assert_eq!(layout.hit((350.0, 5.0), (0.0, 0.0), 3), GridHit::Row(0));
        assert_eq!(layout.hit((10.0, 96.0), (0.0, 0.0), 3), GridHit::Outside);
        assert_eq!(layout.hit((10.0, 5.0), (0.0, 0.0), 0), GridHit::Outside);
        assert_eq!(
            layout.hit((10.0, 5.0), (-100.0, -32.0), 3),
            GridHit::Cell(1, 1)
        );
    }

    #[test]
    fn the_last_row_and_column_show_when_only_partly_in_view() {
        let layout = layout();

        assert_eq!(layout.visible_rows(-16.0, 64.0, 100), 0..3);
        assert_eq!(layout.visible_rows(-32.0, 64.0, 100), 1..3);
        assert_eq!(layout.visible_rows(0.0, 64.0, 0), 0..0);
        assert_eq!(layout.visible_columns(0.0, 100.0), 0..1);
        assert_eq!(layout.visible_columns(0.0, 101.0), 0..2);
        assert_eq!(layout.visible_columns(-100.0, 60.0), 1..3);
        assert_eq!(
            GridLayout::new(32.0, 0.0, &[]).visible_columns(0.0, 9.0),
            0..0
        );
    }

    #[test]
    fn a_row_is_moved_only_when_it_does_not_show_whole() {
        let layout = layout();
        let reveal = |row, align, offset| layout.reveal_row(row, align, offset, 320.0, 100);

        assert_eq!(reveal(5, RowAlign::Center, 0.0), 0.0);
        assert_eq!(reveal(50, RowAlign::Top, 0.0), -1600.0);
        assert_eq!(reveal(50, RowAlign::Center, 0.0), -1456.0);
        assert_eq!(reveal(99, RowAlign::Top, 0.0), -2880.0);
        assert_eq!(reveal(0, RowAlign::Center, -640.0), 0.0);
    }

    #[test]
    fn a_column_is_brought_in_by_its_nearest_edge() {
        let layout = layout();

        assert_eq!(layout.reveal_column(2, 0.0, 200.0), -150.0);
        assert_eq!(layout.reveal_column(0, -150.0, 200.0), 0.0);
        assert_eq!(layout.reveal_column(1, 0.0, 200.0), 0.0);
        assert_eq!(layout.reveal_column(9, -5.0, 200.0), -5.0);
    }

    #[test]
    fn a_point_outside_the_viewport_leads_to_the_cell_nearest_to_it() {
        let layout = GridLayout::new(32.0, 40.0, &[100.0, 50.0]);
        let nearest = |point| layout.nearest(point, (0.0, -64.0), (400.0, 96.0), 10);

        assert_eq!(nearest((0.0, -500.0)), Some((2, 0)));
        assert_eq!(nearest((900.0, 900.0)), Some((4, 1)));
        assert_eq!(nearest((145.0, 1.0)), Some((2, 1)));
        assert_eq!(
            layout.nearest((0.0, 0.0), (0.0, 0.0), (400.0, 96.0), 0),
            None
        );
        assert_eq!(edge_speed(2.0), 24.0);
        assert_eq!(edge_speed(10_000.0), 6000.0);
    }

    #[test]
    fn a_fitted_width_is_whole_device_pixels() {
        assert_eq!(fitted_width(50.2, (8.0, 8.0), 1.0), 67.0);
        let at_fraction = fitted_width(50.2, (8.0, 8.0), 1.25);
        assert_eq!((at_fraction * 1.25).fract(), 0.0);
    }
}
