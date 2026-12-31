//! Table browse and row editing without any I/O (docs/PROJECT.md Part 13): the shape of a table,
//! keyset paging, change-set validation, the statement builder and the SQL preview. Drivers
//! supply an `EditDialect` and run what comes out.

mod builder;
mod count;
mod dialect;
mod filter;
mod page;
mod preview;
mod shape;
mod validate;

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
mod tests;

pub use builder::{ApplyReport, EditPlan, LoadedRow, PlannedStatement, plan_changes};
pub use count::count_template;
pub use dbased_commands::ChangeKind;
pub use dialect::{Bind, EditDialect, Part, Template};
pub use dialect::{hex, quoted_text};
pub use filter::{FilterTerm, check_filter};
pub use page::{BrowsePage, BrowseRow, PageCursor, export_template, finish_page, page_template};
pub use preview::render_preview;
pub use shape::{ShapeColumn, ShapeIdentity, TableKind, TableShape, choose_identity};
pub use validate::validate_changes;

/// Added to a lock timeout during an apply, because the likeliest holder is a transaction left
/// open in an editor tab (docs/PROJECT.md 13.6).
pub const LOCK_TIMEOUT_HINT: &str =
    "another transaction holds a lock on this row, possibly one left open in an editor tab";
