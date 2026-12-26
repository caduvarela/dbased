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
}
