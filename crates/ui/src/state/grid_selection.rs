//! What is selected in a grid, as positions only (docs/PROJECT.md 22.1). Indexes are grid rows
//! and columns.

// @TODO: the strip and the painted ranges ask the rest (22.9, S2 and S3).
#![allow(dead_code)]

use std::ops::Range;

mod gestures;
#[cfg(test)]
// @NOTE: the expected selections are often one range.
#[allow(clippy::single_range_in_vec_init)]
mod tests;

#[cfg(any(test, not(feature = "table-grid")))]
pub use gestures::GridMove;
// @TODO: the grid presses and drags with these (22.9, S3).
#[allow(unused_imports)]
pub use gestures::{GridTarget, SelectModifiers, SelectionDrag};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum GridSelection {
    #[default]
    None,
    /// One cell when `anchor` and `active` are equal.
    Cells {
        anchor: (usize, usize),
        active: (usize, usize),
    },
    /// Sorted ranges that never touch. `Shift` extends the one that holds `anchor`.
    Rows {
        ranges: Vec<Range<usize>>,
        anchor: (usize, usize),
        active: (usize, usize),
    },
    Columns {
        ranges: Vec<Range<usize>>,
        anchor: (usize, usize),
        active: (usize, usize),
    },
    /// Every loaded row, those that arrive later included.
    All { active: (usize, usize) },
}

/// How many rows and columns a grid has now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Extent {
    pub rows: usize,
    pub columns: usize,
}

impl GridSelection {
    pub fn cell(row: usize, column: usize) -> Self {
        Self::Cells {
            anchor: (row, column),
            active: (row, column),
        }
    }

    pub fn row(row: usize) -> Self {
        Self::Rows {
            ranges: one(row..row + 1),
            anchor: (row, 0),
            active: (row, 0),
        }
    }

    pub fn column(column: usize) -> Self {
        Self::Columns {
            ranges: one(column..column + 1),
            anchor: (0, column),
            active: (0, column),
        }
    }

    /// The cell that `F2`, typing and Set NULL act on.
    pub fn active(&self) -> Option<(usize, usize)> {
        match self {
            Self::None => None,
            Self::Cells { active, .. }
            | Self::Rows { active, .. }
            | Self::Columns { active, .. }
            | Self::All { active } => Some(*active),
        }
    }

    /// The cell, when exactly one is selected as a cell.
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

    /// The rows of the rectangle a copy takes, sorted.
    pub fn row_ranges(&self, extent: Extent) -> Vec<Range<usize>> {
        match self {
            Self::None => Vec::new(),
            Self::Cells { anchor, active } => clipped(&one(span(anchor.0, active.0)), extent.rows),
            Self::Rows { ranges, .. } => clipped(ranges, extent.rows),
            Self::Columns { .. } | Self::All { .. } => clipped(&one(0..extent.rows), extent.rows),
        }
    }

    /// The columns of the rectangle a copy takes, sorted.
    pub fn column_ranges(&self, extent: Extent) -> Vec<Range<usize>> {
        match self {
            Self::None => Vec::new(),
            Self::Cells { anchor, active } => {
                clipped(&one(span(anchor.1, active.1)), extent.columns)
            }
            Self::Columns { ranges, .. } => clipped(ranges, extent.columns),
            Self::Rows { .. } | Self::All { .. } => {
                clipped(&one(0..extent.columns), extent.columns)
            }
        }
    }

    pub fn row_count(&self, extent: Extent) -> usize {
        total(&self.row_ranges(extent))
    }

    pub fn column_count(&self, extent: Extent) -> usize {
        total(&self.column_ranges(extent))
    }

    pub fn cell_count(&self, extent: Extent) -> usize {
        self.row_count(extent)
            .saturating_mul(self.column_count(extent))
    }

    pub fn contains(&self, row: usize, column: usize) -> bool {
        match self {
            Self::None => false,
            Self::Cells { anchor, active } => {
                span(anchor.0, active.0).contains(&row)
                    && span(anchor.1, active.1).contains(&column)
            }
            Self::Rows { ranges, .. } => holds(ranges, row),
            Self::Columns { ranges, .. } => holds(ranges, column),
            Self::All { .. } => true,
        }
    }
}

/// A list of one range.
fn one(range: Range<usize>) -> Vec<Range<usize>> {
    std::iter::once(range).collect()
}

/// From one index to the other, both included.
fn span(one: usize, other: usize) -> Range<usize> {
    one.min(other)..one.max(other) + 1
}

fn clipped(ranges: &[Range<usize>], count: usize) -> Vec<Range<usize>> {
    ranges
        .iter()
        .map(|range| range.start.min(count)..range.end.min(count))
        .filter(|range| !range.is_empty())
        .collect()
}

fn total(ranges: &[Range<usize>]) -> usize {
    ranges.iter().map(Range::len).sum()
}

/// Whether sorted ranges hold `index`, by binary search.
pub fn holds(ranges: &[Range<usize>], index: usize) -> bool {
    let after = ranges.partition_point(|range| range.end <= index);
    ranges.get(after).is_some_and(|range| range.start <= index)
}
