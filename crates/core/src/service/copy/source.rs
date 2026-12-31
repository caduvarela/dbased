//! The table a query result can name in an `INSERT` (docs/PROJECT.md 22.5). Every column must
//! come from one table and each from a different column of it, and the statement must name it
//! once. Anything else is `None`, so a wrong table is never named.

use std::collections::HashSet;
use std::sync::Weak;

use dbased_commands::DatabaseKind;
use dbased_sql::{Dialect, names_table_once};

use super::{Origin, QueryOrigin, ResultSource};
use crate::{ColumnSource, Driver, NamedColumn, SourceColumn, SourceTable, TableRef};

/// The table of an `INSERT` and what it takes in each selected column, in their order.
pub(in crate::service) struct SourceTarget {
    pub table: TableRef,
    pub columns: Vec<TargetColumn>,
}

pub(in crate::service) struct TargetColumn {
    pub name: String,
    pub generated: bool,
    pub identity_always: bool,
}

/// `None` for a browse, which knows its table already.
pub(in crate::service) async fn find_table(
    source: &ResultSource,
    selected: &[u32],
) -> Option<SourceTarget> {
    let Origin::Query(query) = &source.origin else {
        return None;
    };
    let (table, columns) = one_table(query, selected)?;
    let target = match table {
        SourceTable::Oid(oid) => looked_up(query, oid, &columns).await?,
        SourceTable::Named { schema, name } => reported(schema, name, &columns)?,
    };
    let dialect = match source.kind {
        DatabaseKind::Postgres => Dialect::Postgres,
        DatabaseKind::MySql => Dialect::MySql,
        DatabaseKind::Sqlite => Dialect::Sqlite,
    };
    names_table_once(&query.statement, &target.table.name, dialect).then_some(target)
}

/// The table all selected columns come from, and their columns in it, all different.
fn one_table(query: &QueryOrigin, selected: &[u32]) -> Option<(SourceTable, Vec<SourceColumn>)> {
    let sources: Vec<&ColumnSource> = selected
        .iter()
        .map(|index| query.sources.get(*index as usize)?.as_ref())
        .collect::<Option<_>>()?;
    let table = &sources.first()?.table;
    if sources.iter().any(|source| &source.table != table) {
        return None;
    }
    let mut seen = HashSet::new();
    let all_differ = sources.iter().all(|source| match &source.column {
        SourceColumn::Number(number) => seen.insert(number.to_string()),
        SourceColumn::Named(name) => seen.insert(name.to_lowercase()),
    });
    let columns = sources.iter().map(|source| source.column.clone()).collect();
    all_differ.then(|| (table.clone(), columns))
}

fn reported(
    schema: Option<String>,
    name: String,
    columns: &[SourceColumn],
) -> Option<SourceTarget> {
    let columns = columns
        .iter()
        .map(|column| match column {
            SourceColumn::Named(name) => Some(TargetColumn {
                name: name.clone(),
                generated: false,
                identity_always: false,
            }),
            SourceColumn::Number(_) => None,
        })
        .collect::<Option<_>>()?;
    // @NOTE: SQLite reports no schema only for its main database.
    let schema = schema.unwrap_or_else(|| "main".to_owned());
    Some(SourceTarget {
        table: TableRef { schema, name },
        columns,
    })
}

/// `None` without the connection, when the table is gone and when the server cannot say.
async fn looked_up(
    query: &QueryOrigin,
    table: u32,
    columns: &[SourceColumn],
) -> Option<SourceTarget> {
    let numbers: Vec<i16> = columns
        .iter()
        .map(|column| match column {
            SourceColumn::Number(number) => Some(*number),
            SourceColumn::Named(_) => None,
        })
        .collect::<Option<_>>()?;
    let driver = query
        .driver
        .as_ref()
        .and_then(Weak::<dyn Driver>::upgrade)?;
    // @NOTE: a failed lookup costs the name only; the copy says it has none.
    let named = driver.name_source(table, &numbers).await.ok()??;
    let columns = numbers
        .iter()
        .map(|number| {
            let column: &NamedColumn = named
                .columns
                .iter()
                .find(|column| column.number == *number)?;
            Some(TargetColumn {
                name: column.name.clone(),
                generated: column.generated,
                identity_always: column.identity_always,
            })
        })
        .collect::<Option<_>>()?;
    Some(SourceTarget {
        table: named.table,
        columns,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn source_of(table: SourceTable, column: SourceColumn) -> Option<ColumnSource> {
        Some(ColumnSource { table, column })
    }

    fn query(statement: &str, sources: Vec<Option<ColumnSource>>) -> ResultSource {
        ResultSource {
            columns: Vec::new(),
            kind: DatabaseKind::Postgres,
            dialect: None,
            origin: Origin::Query(QueryOrigin {
                statement: Arc::from(statement),
                sources,
                driver: None,
            }),
        }
    }

    fn named(table: &str, column: &str) -> Option<ColumnSource> {
        let table = SourceTable::Named {
            schema: Some("public".into()),
            name: table.into(),
        };
        source_of(table, SourceColumn::Named(column.into()))
    }

    #[tokio::test]
    async fn only_distinct_columns_of_one_known_table_are_a_target() {
        let sources = vec![
            named("a", "id"),
            named("a", "name"),
            named("b", "id"),
            named("a", "ID"),
            None,
        ];
        let source = query("select * from a, b", sources);
        let found = find_table(&source, &[1, 0]).await.unwrap();
        assert_eq!(found.table.name, "a");
        let columns: Vec<&str> = found.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(columns, ["name", "id"]);
        for selected in [&[0, 2][..], &[0, 3], &[0, 0], &[0, 4], &[0, 9]] {
            assert!(
                find_table(&source, selected).await.is_none(),
                "{selected:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_numbered_table_has_no_name_once_its_connection_is_gone() {
        let sources = vec![source_of(SourceTable::Oid(1), SourceColumn::Number(1))];
        let source = query("select * from a", sources);
        assert!(find_table(&source, &[0]).await.is_none());
    }
}
