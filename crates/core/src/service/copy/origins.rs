//! Which table column each column of a result shows (docs/PROJECT.md 33.1), for following
//! foreign keys from a query. Anything uncertain is `None`, so no wrong row is ever opened.

use std::collections::HashMap;
use std::sync::Weak;

use dbased_commands::{ColumnOrigin, DatabaseKind, TableName};
use dbased_sql::{Dialect, combines_result_sets, names_table_once};

use super::{Origin, QueryOrigin, ResultSource};
use crate::{ColumnSource, CoreError, Driver, SourceColumn, SourceTable, TableRef};

/// A table and the name of one of its columns.
type Named = Option<(TableRef, String)>;

/// One entry for each column of the result.
pub(in crate::service) async fn column_origins(
    source: &ResultSource,
) -> Result<Vec<Option<ColumnOrigin>>, CoreError> {
    let count = source.columns.len();
    let query = match &source.origin {
        Origin::Table(shape) => {
            let columns = shape.columns.iter();
            return Ok(columns
                .map(|column| Some(origin(shape.table.clone(), column.name.clone(), true)))
                .collect());
        }
        Origin::Query(query) => query,
    };
    let dialect = dialect_of(source.kind);
    if combines_result_sets(&query.statement, dialect) {
        return Ok(vec![None; count]);
    }
    let named = named_columns(query, count).await?;
    let mut once: HashMap<String, bool> = HashMap::new();
    Ok(named
        .into_iter()
        .map(|named| {
            let (table, column) = named?;
            let table_named_once = *once
                .entry(table.name.clone())
                .or_insert_with(|| names_table_once(&query.statement, &table.name, dialect));
            Some(origin(table, column, table_named_once))
        })
        .collect())
}

fn origin(table: TableRef, column: String, table_named_once: bool) -> ColumnOrigin {
    ColumnOrigin {
        table: TableName {
            schema: table.schema,
            name: table.name,
        },
        column,
        table_named_once,
    }
}

fn dialect_of(kind: DatabaseKind) -> Dialect {
    match kind {
        DatabaseKind::Postgres => Dialect::Postgres,
        DatabaseKind::MySql => Dialect::MySql,
        DatabaseKind::Sqlite => Dialect::Sqlite,
    }
}

/// The names of what the server reported; the numbered ones are all asked at once.
async fn named_columns(query: &QueryOrigin, count: usize) -> Result<Vec<Named>, CoreError> {
    let mut named: Vec<Named> = vec![None; count];
    let mut numbered = Vec::new();
    let mut positions = Vec::new();
    for (position, slot) in named.iter_mut().enumerate() {
        let Some(Some(ColumnSource { table, column })) = query.sources.get(position) else {
            continue;
        };
        match (table, column) {
            (SourceTable::Named { schema, name }, SourceColumn::Named(column)) => {
                // @NOTE: SQLite reports no schema only for its main database.
                let schema = schema.clone().unwrap_or_else(|| "main".to_owned());
                let table = TableRef {
                    schema,
                    name: name.clone(),
                };
                *slot = Some((table, column.clone()));
            }
            (SourceTable::Oid(table), SourceColumn::Number(number)) => {
                numbered.push((*table, *number));
                positions.push(position);
            }
            _ => {}
        }
    }
    if numbered.is_empty() {
        return Ok(named);
    }
    let driver = query
        .driver
        .as_ref()
        .and_then(Weak::<dyn Driver>::upgrade)
        .ok_or(CoreError::UnknownConnection)?;
    let found = driver.name_columns(&numbered).await?;
    for (position, found) in positions.into_iter().zip(found) {
        if let Some(slot) = named.get_mut(position) {
            *slot = found;
        }
    }
    Ok(named)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dbased_commands::ColumnMeta;

    use super::*;

    fn named(table: &str, column: &str) -> Option<ColumnSource> {
        Some(ColumnSource {
            table: SourceTable::Named {
                schema: None,
                name: table.into(),
            },
            column: SourceColumn::Named(column.into()),
        })
    }

    fn query(statement: &str, sources: Vec<Option<ColumnSource>>) -> ResultSource {
        let columns = sources
            .iter()
            .map(|_| ColumnMeta {
                name: "c".into(),
                type_name: "TEXT".into(),
                nullable: None,
            })
            .collect();
        ResultSource {
            columns,
            kind: DatabaseKind::Sqlite,
            dialect: None,
            origin: Origin::Query(QueryOrigin {
                statement: Arc::from(statement),
                sources,
                driver: None,
            }),
        }
    }

    #[tokio::test]
    async fn expressions_have_no_origin_and_a_repeated_table_is_told() {
        let sources = vec![named("a", "id"), None, named("b", "id")];
        let mut source = query("select a.id, 1, b.id from a, b, a as other", sources);
        // @NOTE: for SQLite any second source leaves no table named once.
        source.kind = DatabaseKind::MySql;

        let origins = column_origins(&source).await.unwrap();

        let first = origins[0].as_ref().unwrap();
        assert_eq!(first.table.schema, "main");
        assert!(!first.table_named_once);
        assert!(origins[1].is_none());
        assert!(origins[2].as_ref().unwrap().table_named_once);
    }

    #[tokio::test]
    async fn a_set_operator_leaves_no_origin() {
        let source = query(
            "select id from a union select id from b",
            vec![named("a", "id")],
        );

        assert_eq!(column_origins(&source).await.unwrap(), [None]);
    }
}
