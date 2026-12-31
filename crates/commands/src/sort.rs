//! Ordering the rows of a grid (docs/PROJECT.md 32.5).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

/// The one column a grid is ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortKey {
    /// Index into the columns of the result or of the table.
    pub column: u32,
    pub direction: SortDirection,
}

impl SortKey {
    /// What a click on the header of `column` leads to: ascending, descending, none.
    pub fn after_click(current: Option<SortKey>, column: u32) -> Option<SortKey> {
        let direction = match current.filter(|key| key.column == column) {
            None => SortDirection::Ascending,
            Some(key) if key.direction == SortDirection::Ascending => SortDirection::Descending,
            Some(_) => return None,
        };
        Some(SortKey { column, direction })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_goes_ascending_descending_none_and_another_column_starts_over() {
        let first = SortKey::after_click(None, 1);
        let second = SortKey::after_click(first, 1);

        assert_eq!(
            first.map(|key| key.direction),
            Some(SortDirection::Ascending)
        );
        assert_eq!(
            second.map(|key| key.direction),
            Some(SortDirection::Descending)
        );
        assert_eq!(SortKey::after_click(second, 1), None);
        assert_eq!(
            SortKey::after_click(second, 2).map(|key| key.direction),
            Some(SortDirection::Ascending)
        );
    }
}
