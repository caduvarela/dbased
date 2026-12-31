use super::dialect::{EditDialect, Template};
use super::filter::push_filter;
use super::shape::TableShape;

/// The exact count of a table tab (docs/PROJECT.md 26.2), of the rows its filter keeps. Only
/// catalog names, quoted by the dialect, are put into the text.
pub fn count_template(dialect: &dyn EditDialect, shape: &TableShape) -> Template {
    let mut out = Template::default();
    out.sql("SELECT count(*) FROM ")
        .sql(&dialect.table_name(&shape.table));
    push_filter(&mut out, dialect, shape);
    out
}
