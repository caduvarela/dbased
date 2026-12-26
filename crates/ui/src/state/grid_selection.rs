//! What is selected in a grid, as positions only (docs/PROJECT.md 22.1). Indexes are grid rows
//! and columns.

use std::ops::Range;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum GridSelection {
    #[default]
    None,
    /// One cell when `anchor` and `active` are equal.
    Cells {
        anchor: (usize, usize),
        active: (usize, usize),
    },
    /// Sorted ranges that never touch.
    Rows {
        ranges: Vec<Range<usize>>,
        active: (usize, usize),
    },
    Columns {
        ranges: Vec<Range<usize>>,
        active: (usize, usize),
    },
    // @NOTE: the library table cannot select everything; the painted grid does.
    #[expect(dead_code)]
    All { active: (usize, usize) },
}

/// A keyboard move; the page moves carry how many rows a page holds.
#[cfg_attr(feature = "table-grid", allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridMove {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp(usize),
    PageDown(usize),
}

impl GridSelection {
    /// The cell, when exactly one is selected.
    pub fn single_cell(&self) -> Option<(usize, usize)> {
        match self {
            Self::Cells { anchor, active } if anchor == active => Some(*active),
            _ => None,
        }
    }

    /// The row, when exactly one whole row is selected.
    pub fn single_row(&self) -> Option<usize> {
        let Self::Rows { ranges, .. } = self else {
            return None;
        };
        match ranges.as_slice() {
            [rows] if rows.len() == 1 => Some(rows.start),
            _ => None,
        }
    }
}

#[cfg_attr(feature = "table-grid", allow(dead_code))]
impl GridSelection {
    /// What a move selects, or None when it does nothing. A cell moves as a cell; a row, or
    /// nothing, moves up and down by rows; a column moves sideways by columns.
    pub fn moved(&self, step: GridMove, rows: usize, columns: usize) -> Option<Self> {
        match self.single_cell() {
            Some(cell) => moved_cell(cell, step, rows, columns).map(|(row, column)| Self::Cells {
                anchor: (row, column),
                active: (row, column),
            }),
            None => self.moved_line(step, rows, columns),
        }
    }

    fn moved_line(&self, step: GridMove, rows: usize, columns: usize) -> Option<Self> {
        let row = self.single_row();
        let column = self.single_column();
        let last_row = rows.checked_sub(1);
        let last_column = columns.saturating_sub(1);
        let current = row.unwrap_or(0);
        match step {
            GridMove::Up => last_row.map(|_| Self::row(current.saturating_sub(1))),
            GridMove::Down => {
                let last = last_row?;
                Some(Self::row(row.map_or(0, |row| (row + 1).min(last))))
            }
            GridMove::PageUp(page) => Some(Self::row(current.saturating_sub(page))),
            GridMove::PageDown(page) => last_row.map(|last| Self::row((current + page).min(last))),
            GridMove::Left => Some(Self::column(column.unwrap_or(0).saturating_sub(1))),
            GridMove::Right => {
                let current = column.unwrap_or(0);
                Some(Self::column((current + 1).min(last_column.max(current))))
            }
            GridMove::Home if column.is_some() => Some(Self::column(0)),
            GridMove::End if column.is_some() => Some(Self::column(last_column)),
            GridMove::Home => last_row.map(|_| Self::row(0)),
            GridMove::End => last_row.map(Self::row),
        }
    }

    pub fn row(row: usize) -> Self {
        Self::Rows {
            ranges: std::iter::once(row..row + 1).collect(),
            active: (row, 0),
        }
    }

    pub fn column(column: usize) -> Self {
        Self::Columns {
            ranges: std::iter::once(column..column + 1).collect(),
            active: (0, column),
        }
    }

    /// The column, when exactly one whole column is selected.
    pub fn single_column(&self) -> Option<usize> {
        let Self::Columns { ranges, .. } = self else {
            return None;
        };
        match ranges.as_slice() {
            [columns] if columns.len() == 1 => Some(columns.start),
            _ => None,
        }
    }
}

#[cfg_attr(feature = "table-grid", allow(dead_code))]
fn moved_cell(
    (row, column): (usize, usize),
    step: GridMove,
    rows: usize,
    columns: usize,
) -> Option<(usize, usize)> {
    let last_row = rows.saturating_sub(1);
    let last_column = columns.saturating_sub(1);
    let cell = match step {
        GridMove::Up | GridMove::Down | GridMove::PageDown(_) if rows == 0 => return None,
        GridMove::Up => (row.saturating_sub(1), column),
        GridMove::Down => ((row + 1).min(last_row.max(row)), column),
        GridMove::PageUp(page) => (row.saturating_sub(page), column),
        GridMove::PageDown(page) => ((row + page).min(last_row), column),
        GridMove::Left => (row, column.saturating_sub(1)),
        GridMove::Right => (row, (column + 1).min(last_column.max(column))),
        GridMove::Home => (row, 0),
        GridMove::End => (row, last_column),
    };
    Some(cell)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_of_cells_is_not_a_single_cell() {
        let one = GridSelection::Cells {
            anchor: (1, 2),
            active: (1, 2),
        };
        let two = GridSelection::Cells {
            anchor: (1, 2),
            active: (2, 2),
        };

        assert_eq!(one.single_cell(), Some((1, 2)));
        assert_eq!(one.single_row(), None);
        assert_eq!(two.single_cell(), None);
    }

    #[test]
    fn only_one_row_counts_as_a_single_row() {
        let rows = |ranges: &[(usize, usize)]| GridSelection::Rows {
            ranges: ranges.iter().map(|(start, end)| *start..*end).collect(),
            active: (0, 0),
        };

        assert_eq!(rows(&[(3, 4)]).single_row(), Some(3));
        assert_eq!(rows(&[(3, 5)]).single_row(), None);
        assert_eq!(rows(&[(0, 1), (3, 4)]).single_row(), None);
    }

    #[test]
    fn a_cell_stays_a_cell_and_stops_at_the_edges() {
        let cell = |row, column| GridSelection::Cells {
            anchor: (row, column),
            active: (row, column),
        };
        let moved = |step| cell(0, 2).moved(step, 10, 3);

        assert_eq!(moved(GridMove::Up), Some(cell(0, 2)));
        assert_eq!(moved(GridMove::Right), Some(cell(0, 2)));
        assert_eq!(moved(GridMove::Down), Some(cell(1, 2)));
        assert_eq!(moved(GridMove::PageDown(50)), Some(cell(9, 2)));
        assert_eq!(moved(GridMove::Home), Some(cell(0, 0)));
    }

    #[test]
    fn with_nothing_selected_the_keys_move_over_rows_and_then_columns() {
        let none = GridSelection::None;
        let moved = |step| none.moved(step, 10, 3);

        assert_eq!(moved(GridMove::Down), Some(GridSelection::row(0)));
        assert_eq!(moved(GridMove::End), Some(GridSelection::row(9)));
        assert_eq!(moved(GridMove::Right), Some(GridSelection::column(1)));
        assert_eq!(none.moved(GridMove::Down, 0, 3), None);
        assert_eq!(
            GridSelection::column(1).moved(GridMove::End, 10, 3),
            Some(GridSelection::column(2))
        );
    }
}
