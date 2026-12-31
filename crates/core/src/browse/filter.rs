//! The rows a browse is narrowed to (docs/PROJECT.md 33.1): the filter is checked against the
//! shape here and written with every value bound.

use std::fmt;

use dbased_commands::{FilterCondition, RowFilter, Value};

use super::dialect::{EditDialect, Template};
use super::shape::{ShapeColumn, TableShape};
use crate::CoreError;

/// One checked condition: the column as an index into the shape, and the value to bind.
#[derive(Clone, PartialEq)]
pub struct FilterTerm {
    pub column: u32,
    pub value: Value,
}

// @NOTE: the value may be personal data, so it is never printed.
impl fmt::Debug for FilterTerm {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FilterTerm")
            .field("column", &self.column)
            .finish_non_exhaustive()
    }
}

/// Refuses a filter with no condition, an unknown column, a `NULL`, or a value the column
/// cannot be compared with.
pub fn check_filter(
    dialect: &dyn EditDialect,
    shape: &TableShape,
    filter: &RowFilter,
) -> Result<Vec<FilterTerm>, CoreError> {
    if filter.conditions.is_empty() {
        return Err(CoreError::InvalidFilter);
    }
    filter
        .conditions
        .iter()
        .map(|condition| check_condition(dialect, shape, condition))
        .collect()
}

fn check_condition(
    dialect: &dyn EditDialect,
    shape: &TableShape,
    condition: &FilterCondition,
) -> Result<FilterTerm, CoreError> {
    let position =
        column_position(dialect, shape, &condition.column).ok_or(CoreError::InvalidFilter)?;
    let column = shape
        .columns
        .get(position)
        .ok_or(CoreError::InvalidFilter)?;
    let value = &condition.value;
    if *value == Value::Null || !dialect.can_filter_by(column, value) {
        return Err(CoreError::InvalidFilter);
    }
    Ok(FilterTerm {
        column: u32::try_from(position).map_err(|_| CoreError::InvalidFilter)?,
        value: value.clone(),
    })
}

/// The exact name first; where the database ignores case in names, the one that only differs
/// in it.
fn column_position(dialect: &dyn EditDialect, shape: &TableShape, name: &str) -> Option<usize> {
    let find = |same: &dyn Fn(&ShapeColumn) -> bool| shape.columns.iter().position(same);
    find(&|column| column.name == name).or_else(|| {
        dialect
            .names_ignore_case()
            .then(|| find(&|column| column.name.eq_ignore_ascii_case(name)))
            .flatten()
    })
}

/// Writes ` WHERE` and the conditions of the shape's filter; `false` when it has none.
///
/// The comparison is the column's own `=`, so it follows its collation and can use its index.
pub(super) fn push_filter(
    out: &mut Template,
    dialect: &dyn EditDialect,
    shape: &TableShape,
) -> bool {
    let table = dialect.quote_identifier(&shape.table.name);
    let mut written = false;
    for term in &shape.filter {
        let Some(column) = shape.columns.get(term.column as usize) else {
            continue;
        };
        out.sql(if written { " AND " } else { " WHERE " });
        let name = dialect.quote_identifier(&column.name);
        out.sql(&format!("{table}.{name} = "));
        dialect.key_operand(out, column, &term.value);
        written = true;
    }
    written
}
