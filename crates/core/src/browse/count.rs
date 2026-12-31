use super::dialect::{EditDialect, Template};
use crate::TableRef;

/// The exact count of a table tab (docs/PROJECT.md 26.2). Only catalog names, quoted by the
/// dialect, are put into the text.
pub fn count_template(dialect: &dyn EditDialect, table: &TableRef) -> Template {
    let mut out = Template::default();
    out.sql("SELECT count(*) FROM ")
        .sql(&dialect.table_name(table));
    out
}
