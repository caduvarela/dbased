//! Table browse and row editing without any I/O (docs/PROJECT.md Part 13): the shape of a table,
//! keyset paging, change-set validation, the statement builder and the SQL preview. Drivers
//! supply an `EditDialect` and run what comes out.

mod builder;
mod dialect;
mod page;
mod preview;
mod shape;
mod validate;

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

pub use builder::{ApplyReport, EditPlan, LoadedRow, PlannedStatement, plan_changes};
pub use dbased_commands::ChangeKind;
pub use dialect::{Bind, EditDialect, Part, Template};
pub use dialect::{hex, quoted_text};
pub use page::{BrowsePage, BrowseRow, PageCursor, finish_page, page_template};
pub use preview::render_preview;
pub use shape::{ShapeColumn, ShapeIdentity, TableKind, TableShape, choose_identity};
pub use validate::validate_changes;

/// Rows per portion, shared with the ad-hoc page size (docs/PROJECT.md 2.4).
pub const BROWSE_PORTION: u64 = 200;

/// Added to a lock timeout during an apply, because the likeliest holder is a transaction left
/// open in an editor tab (docs/PROJECT.md 13.6).
pub const LOCK_TIMEOUT_HINT: &str =
    "another transaction holds a lock on this row, possibly one left open in an editor tab";
