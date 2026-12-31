//! What a press, a drag and a key make of a selection (docs/PROJECT.md 22.2), as pure steps.

use std::ops::Range;

use super::{Extent, GridSelection, holds, one, span};

/// What the pointer is on.
#[cfg_attr(feature = "table-grid", allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridTarget {
    Cell(usize, usize),
    /// A row number, or the row beside its columns.
    Row(usize),
    /// A column header.
    Column(usize),
    /// Above the row numbers.
    Corner,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SelectModifiers {
    /// `Shift`.
    pub extend: bool,
    /// `Ctrl`, or `Cmd` on macOS.
    pub toggle: bool,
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
    /// The first and the last loaded row.
    Top,
    Bottom,
}

impl GridMove {
    fn is_sideways(self) -> bool {
        matches!(self, Self::Left | Self::Right | Self::Home | Self::End)
    }
}

/// What a drag selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragKind {
    Cells,
    Rows,
    Columns,
}

#[cfg_attr(feature = "table-grid", allow(dead_code))]
impl DragKind {
    /// Whether dragging sideways changes the selection.
    pub fn spans_columns(self) -> bool {
        self != Self::Rows
    }

    pub fn spans_rows(self) -> bool {
        self != Self::Columns
    }
}

/// A press that may go on as a drag: what it started from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionDrag {
    pub kind: DragKind,
    anchor: (usize, usize),
    /// The rows or columns the drag does not touch.
    others: Vec<Range<usize>>,
    /// `Ctrl` on something selected takes the dragged range out.
    removing: bool,
}

#[cfg_attr(feature = "table-grid", allow(dead_code))]
impl SelectionDrag {
    /// The selection with the pointer over `cell`; only its row counts for rows, and only
    /// its column for columns.
    pub fn to(&self, cell: (usize, usize)) -> GridSelection {
        let (from, to) = match self.kind {
            DragKind::Cells => {
                return GridSelection::Cells {
                    anchor: self.anchor,
                    active: cell,
                };
            }
            DragKind::Rows => (self.anchor.0, cell.0),
            DragKind::Columns => (self.anchor.1, cell.1),
        };
        let dragged = span(from, to);
        let ranges = if self.removing {
            without(&self.others, &dragged)
        } else {
            with(&self.others, dragged)
        };
        let Some(first) = ranges.first().map(|range| range.start) else {
            return GridSelection::None;
        };
        // @NOTE: the active cell stays inside the selection.
        let last_held = if holds(&ranges, to) { to } else { first };
        match self.kind {
            DragKind::Rows => GridSelection::Rows {
                ranges,
                anchor: self.anchor,
                active: (last_held, self.anchor.1),
            },
            _ => GridSelection::Columns {
                ranges,
                anchor: self.anchor,
                active: (self.anchor.0, last_held),
            },
        }
    }
}

#[cfg_attr(feature = "table-grid", allow(dead_code))]
impl GridSelection {
    /// A press on `target`: what is selected at once, and the drag it may become.
    pub fn press(
        &self,
        target: GridTarget,
        modifiers: SelectModifiers,
        extent: Extent,
    ) -> (Self, Option<SelectionDrag>) {
        let (kind, cell) = match target {
            GridTarget::Cell(row, column) => (DragKind::Cells, (row, column)),
            GridTarget::Row(row) => (DragKind::Rows, (row, 0)),
            GridTarget::Column(column) => (DragKind::Columns, (0, column)),
            GridTarget::Corner => return (self.all(extent), None),
        };
        let held = self.anchor().filter(|_| modifiers.extend);
        let anchor = held.unwrap_or(cell);
        let mut drag = SelectionDrag {
            kind,
            anchor,
            others: Vec::new(),
            removing: false,
        };
        if kind != DragKind::Cells {
            let current = self.lines(kind, extent);
            if held.is_some() {
                let index = line_of(kind, anchor);
                let apart = |range: &Range<usize>| !range.contains(&index);
                drag.others = current.into_iter().filter(apart).collect();
            } else if modifiers.toggle {
                drag.removing = holds(&current, line_of(kind, cell));
                drag.others = current;
            }
        }
        (drag.to(cell), Some(drag))
    }

    /// The whole rows or columns already selected, for `Shift` and `Ctrl` to build on.
    fn lines(&self, kind: DragKind, extent: Extent) -> Vec<Range<usize>> {
        match (self, kind) {
            (Self::Rows { ranges, .. }, DragKind::Rows) => ranges.clone(),
            (Self::Columns { ranges, .. }, DragKind::Columns) => ranges.clone(),
            (Self::All { .. }, DragKind::Rows) => self.row_ranges(extent),
            (Self::All { .. }, DragKind::Columns) => self.column_ranges(extent),
            _ => Vec::new(),
        }
    }

    /// Where `Shift` extends from.
    fn anchor(&self) -> Option<(usize, usize)> {
        match self {
            Self::None => None,
            Self::Cells { anchor, .. }
            | Self::Rows { anchor, .. }
            | Self::Columns { anchor, .. } => Some(*anchor),
            Self::All { active } => Some(*active),
        }
    }

    /// What a key selects, or None when it does nothing. Without `extend` a larger selection
    /// becomes its active cell, moved.
    pub fn moved(&self, step: GridMove, extend: bool, extent: Extent) -> Option<Self> {
        let Some(active) = self.active() else {
            let first = match step {
                GridMove::Bottom => (extent.rows.checked_sub(1)?, 0),
                _ => (0, 0),
            };
            return (extent.rows > 0 && extent.columns > 0).then(|| Self::cell(first.0, first.1));
        };
        let target = moved_cell(active, step, extent)?;
        if !extend {
            return Some(Self::cell(target.0, target.1));
        }
        let kind = match self {
            Self::Rows { .. } => DragKind::Rows,
            Self::Columns { .. } => DragKind::Columns,
            _ => {
                return Some(Self::Cells {
                    anchor: self.anchor().unwrap_or(active),
                    active: target,
                });
            }
        };
        // @NOTE: whole rows have no columns to extend over, and the other way round.
        if step.is_sideways() == (kind == DragKind::Rows) {
            return Some(self.with_active(target));
        }
        let cell = match kind {
            DragKind::Rows => GridTarget::Row(target.0),
            _ => GridTarget::Column(target.1),
        };
        let modifiers = SelectModifiers {
            extend: true,
            toggle: false,
        };
        let (mut extended, _) = self.press(cell, modifiers, extent);
        match &mut extended {
            Self::Rows { active: held, .. } => held.1 = active.1,
            Self::Columns { active: held, .. } => held.0 = active.0,
            _ => {}
        }
        Some(extended)
    }

    fn with_active(&self, cell: (usize, usize)) -> Self {
        let mut moved = self.clone();
        match &mut moved {
            Self::None => {}
            Self::Cells { active, .. }
            | Self::Rows { active, .. }
            | Self::Columns { active, .. }
            | Self::All { active } => *active = cell,
        }
        moved
    }

    /// Everything loaded; nothing when there is nothing.
    pub fn all(&self, extent: Extent) -> Self {
        if extent.rows == 0 || extent.columns == 0 {
            return Self::None;
        }
        Self::All {
            active: self.active().unwrap_or((0, 0)),
        }
    }

    /// The whole rows of the selection (`Shift+Space`).
    pub fn whole_rows(&self, extent: Extent) -> Self {
        match self {
            Self::None | Self::Rows { .. } => self.clone(),
            Self::Columns { .. } | Self::All { .. } => self.all(extent),
            Self::Cells { anchor, active } => Self::Rows {
                ranges: one(span(anchor.0, active.0)),
                anchor: *anchor,
                active: *active,
            },
        }
    }

    /// The whole columns of the selection (`Ctrl+Space`).
    pub fn whole_columns(&self, extent: Extent) -> Self {
        match self {
            Self::None | Self::Columns { .. } => self.clone(),
            Self::Rows { .. } | Self::All { .. } => self.all(extent),
            Self::Cells { anchor, active } => Self::Columns {
                ranges: one(span(anchor.1, active.1)),
                anchor: *anchor,
                active: *active,
            },
        }
    }

    /// The selection after the new rows pinned above the loaded ones went from `before` to
    /// `after`: its active cell, moved along, or nothing if that row is gone.
    pub fn following_new_rows(&self, before: usize, after: usize) -> Self {
        let Some((row, column)) = self.active().filter(|_| before != after) else {
            return self.clone();
        };
        if row >= before {
            return Self::cell(row - before + after, column);
        }
        // @NOTE: which new row went is not known, so no other one is taken for it.
        if after > before {
            Self::cell(row, column)
        } else {
            Self::None
        }
    }
}

fn line_of(kind: DragKind, (row, column): (usize, usize)) -> usize {
    match kind {
        DragKind::Columns => column,
        _ => row,
    }
}

/// Sorted ranges plus one, joined where they overlap or touch.
fn with(ranges: &[Range<usize>], added: Range<usize>) -> Vec<Range<usize>> {
    let mut all: Vec<_> = ranges.to_vec();
    all.push(added);
    all.sort_by_key(|range| range.start);
    let mut joined: Vec<Range<usize>> = Vec::with_capacity(all.len());
    for range in all {
        match joined.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => joined.push(range),
        }
    }
    joined
}

fn without(ranges: &[Range<usize>], taken: &Range<usize>) -> Vec<Range<usize>> {
    ranges
        .iter()
        .flat_map(|range| {
            let before = range.start..range.end.min(taken.start);
            let after = range.start.max(taken.end)..range.end;
            [before, after]
        })
        .filter(|range| !range.is_empty())
        .collect()
}

#[cfg_attr(feature = "table-grid", allow(dead_code))]
fn moved_cell(
    (row, column): (usize, usize),
    step: GridMove,
    extent: Extent,
) -> Option<(usize, usize)> {
    let last_row = extent.rows.saturating_sub(1);
    let last_column = extent.columns.saturating_sub(1);
    if extent.rows == 0 && !step.is_sideways() {
        return None;
    }
    let cell = match step {
        GridMove::Up => (row.saturating_sub(1), column),
        GridMove::Down => ((row + 1).min(last_row.max(row)), column),
        GridMove::PageUp(page) => (row.saturating_sub(page), column),
        GridMove::PageDown(page) => ((row + page).min(last_row), column),
        GridMove::Top => (0, column),
        GridMove::Bottom => (last_row, column),
        GridMove::Left => (row, column.saturating_sub(1)),
        GridMove::Right => (row, (column + 1).min(last_column.max(column))),
        GridMove::Home => (row, 0),
        GridMove::End => (row, last_column),
    };
    Some(cell)
}
