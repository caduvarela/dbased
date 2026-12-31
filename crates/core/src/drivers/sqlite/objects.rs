//! The triggers of the file, the only group of the tree SQLite has (docs/PROJECT.md 33.2).

use dbased_commands::{
    Ddl, DdlOrigin, Details, MetadataItem, MetadataItemKind, MetadataNode, TableName,
};
use sqlx::sqlite::SqlitePool;

use super::details::terminated;
use super::errors::map_sqlx_error;
use crate::{CoreError, DatabaseErrorInfo, ObjectList};

const MAIN_SCHEMA: &str = "main";

pub(super) async fn list(
    pool: &SqlitePool,
    node: &MetadataNode,
    limit: usize,
) -> Result<ObjectList, CoreError> {
    let MetadataNode::Triggers { schema } = node else {
        return Ok(ObjectList::default());
    };
    if schema != MAIN_SCHEMA {
        return Ok(ObjectList::default());
    }
    let query_limit = i64::try_from(limit).unwrap_or(i64::MAX).saturating_add(1);
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT name, tbl_name FROM main.sqlite_schema WHERE type = 'trigger' LIMIT ?",
    )
    .bind(query_limit)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    let items = rows.into_iter().map(|(name, table)| MetadataItem {
        kind: MetadataItemKind::Trigger { table },
        name,
    });
    Ok(ObjectList::new(items.collect(), limit, Vec::new()))
}

/// The text as it was typed.
pub(super) async fn trigger(
    pool: &SqlitePool,
    table: &TableName,
    name: &str,
) -> Result<Details, CoreError> {
    let found = if table.schema == MAIN_SCHEMA {
        sqlx::query_scalar::<_, String>(
            "SELECT sql FROM main.sqlite_schema \
             WHERE type = 'trigger' AND name = ? AND tbl_name = ? COLLATE NOCASE",
        )
        .bind(name)
        .bind(&table.name)
        .fetch_optional(pool)
        .await
        .map_err(map_sqlx_error)?
    } else {
        None
    };
    let Some(sql) = found else {
        let message = format!("no such trigger: {name}");
        return Err(CoreError::Database(DatabaseErrorInfo::new("1", message)));
    };
    Ok(Details::Ddl(Ddl {
        sql: format!("{}\n", terminated(&sql)),
        origin: DdlOrigin::AsTyped,
        gaps: Vec::new(),
        notes: Vec::new(),
    }))
}
