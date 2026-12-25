use dbased_commands::Value;

use super::dialect::{EditDialect, Template};
use super::shape::{ShapeColumn, ShapeIdentity, TableShape};

/// Where the next portion of a browse starts (docs/PROJECT.md 13.1).
#[derive(Debug, Clone, PartialEq)]
pub enum PageCursor {
    Start,
    /// Keyset: the key values of the last loaded row; for SQLite `rowid` it is its one value.
    After(Vec<Value>),
    /// Tables and views without a key.
    Offset(u64),
}

impl PageCursor {
    /// The cursor to use before anything was loaded.
    pub fn start() -> Self {
        Self::Start
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrowseRow {
    pub values: Vec<Value>,
    /// SQLite `rowid` identity only.
    pub rowid: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrowsePage {
    pub rows: Vec<BrowseRow>,
    /// Whether the table goes on after these rows.
    pub more: bool,
    pub next: PageCursor,
}

/// The browse `SELECT`. It asks for one row more than `limit`: that row only tells whether
/// more exist (docs/PROJECT.md 13.1).
pub fn page_template(
    dialect: &dyn EditDialect,
    shape: &TableShape,
    cursor: &PageCursor,
    limit: u64,
) -> Template {
    let mut out = Template::default();
    out.sql("SELECT ")
        .sql(&dialect.select_list(shape))
        .sql(" FROM ")
        .sql(&dialect.table_name(&shape.table));
    let keys = key_columns(shape);
    if keys.is_empty() {
        if let Some(order) = dialect.keyless_order(shape) {
            out.sql(" ORDER BY ").sql(&order);
        }
    } else {
        if let PageCursor::After(values) = cursor
            && values.len() == keys.len()
        {
            push_after(&mut out, dialect, shape, &keys, values);
        }
        out.sql(" ORDER BY ");
        out.sql(&key_terms(dialect, shape, &keys, |name, column| {
            dialect.order_term(name, column)
        }));
    }
    out.sql(&format!(" LIMIT {}", limit.saturating_add(1)));
    if let PageCursor::Offset(offset) = cursor
        && keys.is_empty()
    {
        out.sql(&format!(" OFFSET {offset}"));
    }
    out
}

fn push_after(
    out: &mut Template,
    dialect: &dyn EditDialect,
    shape: &TableShape,
    keys: &[ShapeColumn],
    values: &[Value],
) {
    let terms = key_terms(dialect, shape, keys, |name, column| {
        dialect.after_term(name, column)
    });
    out.sql(" WHERE (").sql(&terms).sql(") > (");
    for (position, (column, value)) in keys.iter().zip(values).enumerate() {
        if position > 0 {
            out.sql(", ");
        }
        dialect.after_operand(out, column, value);
    }
    out.sql(")");
}

// @NOTE: qualified because an unqualified `ORDER BY` name prefers a select item of the same
// name, and a cast keeps the name of its column (Postgres would sort `n` as text).
fn key_terms(
    dialect: &dyn EditDialect,
    shape: &TableShape,
    keys: &[ShapeColumn],
    term: impl Fn(String, &ShapeColumn) -> String,
) -> String {
    let table = dialect.quote_identifier(&shape.table.name);
    let terms: Vec<String> = keys
        .iter()
        .map(|column| {
            let qualified = format!("{table}.{}", dialect.quote_identifier(&column.name));
            term(qualified, column)
        })
        .collect();
    terms.join(", ")
}

/// The key columns in order, with the SQLite row id as a pseudo column.
pub(super) fn key_columns(shape: &TableShape) -> Vec<ShapeColumn> {
    match &shape.identity {
        ShapeIdentity::RowId { alias } => vec![rowid_column(alias)],
        _ => shape
            .key_columns()
            .iter()
            .filter_map(|index| shape.columns.get(*index as usize).cloned())
            .collect(),
    }
}

pub(super) fn rowid_column(alias: &str) -> ShapeColumn {
    ShapeColumn {
        name: alias.to_owned(),
        declared_type: "INTEGER".to_owned(),
        nullable: false,
        has_default: false,
        read_only: None,
        decode_type: "INTEGER".to_owned(),
        assign_type: None,
        collation: None,
    }
}

/// Cuts the extra row off and works out what follows (13.1).
pub fn finish_page(
    shape: &TableShape,
    cursor: &PageCursor,
    mut rows: Vec<BrowseRow>,
    limit: u64,
) -> BrowsePage {
    let wanted = usize::try_from(limit).unwrap_or(usize::MAX);
    let more = rows.len() > wanted;
    rows.truncate(wanted);
    let next = next_cursor(shape, cursor, &rows);
    BrowsePage { rows, more, next }
}

fn next_cursor(shape: &TableShape, cursor: &PageCursor, rows: &[BrowseRow]) -> PageCursor {
    let Some(last) = rows.last() else {
        return cursor.clone();
    };
    if shape.pages_by_key() {
        return PageCursor::After(key_values(shape, last));
    }
    let before = match cursor {
        PageCursor::Offset(offset) => *offset,
        PageCursor::Start | PageCursor::After(_) => 0,
    };
    PageCursor::Offset(before.saturating_add(rows.len() as u64))
}

/// The values that identify a loaded row in key order.
pub(super) fn key_values(shape: &TableShape, row: &BrowseRow) -> Vec<Value> {
    match &shape.identity {
        ShapeIdentity::RowId { .. } => row.rowid.map(Value::Int).into_iter().collect(),
        _ => shape
            .key_columns()
            .iter()
            .filter_map(|index| row.values.get(*index as usize).cloned())
            .collect(),
    }
}
