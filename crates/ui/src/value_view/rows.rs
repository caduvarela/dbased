//! How much of a text fits on screen, wraps counted (docs/PROJECT.md, 23.4).

use super::Limits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowCut {
    /// The bytes of the text to show, ending between characters.
    pub shown_bytes: usize,
    pub rows: usize,
    pub is_cut: bool,
}

/// Cuts at `limits.screen_rows`, for lines that wrap at `wrap_columns` characters.
// @NOTE: an estimate: every character counts as one column, tabs as `tab_columns`.
pub fn cut(text: &str, wrap_columns: usize, limits: &Limits) -> RowCut {
    let wrap_columns = wrap_columns.max(1);
    let (mut rows, mut column) = (usize::from(!text.is_empty()), 0usize);
    let mut new_line = false;
    for (offset, character) in text.char_indices() {
        let width = match character {
            '\n' | '\r' => 0,
            '\t' => limits.tab_columns,
            _ => 1,
        };
        let wraps = width > 0 && column > 0 && column + width > wrap_columns;
        if new_line || wraps {
            if rows >= limits.screen_rows {
                return RowCut {
                    shown_bytes: offset,
                    rows,
                    is_cut: true,
                };
            }
            rows += 1;
            column = 0;
        }
        new_line = character == '\n';
        column += width;
    }
    RowCut {
        shown_bytes: text.len(),
        rows,
        is_cut: false,
    }
}
