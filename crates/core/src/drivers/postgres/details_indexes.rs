//! Indexes (docs/PROJECT.md 19.2).

use std::collections::HashMap;

use dbased_commands::{
    Details, IndexColumn, IndexCondition, IndexDetail, IndexKeyKind, IndexState,
};
use sqlx::postgres::{PgPool, PgRow};

use super::details::{Relation, begin_read, column, letter};
use super::errors::map_sqlx_error;
use crate::CoreError;

// @NOTE: `indkey` and `indoption` count from 0; a 0 in `indkey` stands for an expression.
const INDEXES_SQL: &str = "\
    SELECT i.relname::text AS name, am.amname::text AS method, x.indisunique, x.indisvalid, \
        x.indnkeyatts::int4 AS key_count, \
        pg_get_expr(x.indpred, x.indrelid, true) AS condition, \
        obj_description(i.oid, 'pg_class') AS comment, \
        pg_get_indexdef(i.oid) AS definition, \
        ARRAY(SELECT COALESCE(a.attname::text, pg_get_indexdef(i.oid, k, true)) \
            FROM generate_series(1, x.indnatts) k \
            LEFT JOIN pg_attribute a \
                ON a.attrelid = x.indrelid AND a.attnum = x.indkey[k - 1] \
            ORDER BY k) AS columns, \
        ARRAY(SELECT (x.indoption[k - 1]::int4 & 1) = 1 \
            FROM generate_series(1, x.indnkeyatts) k ORDER BY k) AS descending, \
        (SELECT k.contype::text FROM pg_constraint k WHERE k.conindid = i.oid \
            AND k.conrelid = x.indrelid AND k.contype IN ('p', 'u', 'x')) AS backs \
    FROM pg_index x \
    JOIN pg_class i ON i.oid = x.indexrelid \
    JOIN pg_am am ON am.oid = i.relam \
    WHERE x.indrelid = $1 \
    ORDER BY i.relname";

const SIZES_SQL: &str = "\
    SELECT i.relname::text AS name, \
        CASE WHEN i.relkind = 'I' \
            THEN (SELECT COALESCE(sum(pg_relation_size(t.relid)), 0) \
                FROM pg_partition_tree(i.oid) t) \
            ELSE pg_relation_size(i.oid) END::int8 AS bytes \
    FROM pg_index x JOIN pg_class i ON i.oid = x.indexrelid WHERE x.indrelid = $1";

pub(super) async fn load(pool: &PgPool, relation: &Relation) -> Result<Details, CoreError> {
    let mut transaction = begin_read(pool).await?;
    let rows = sqlx::query(INDEXES_SQL)
        .bind(relation.oid)
        .fetch_all(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
    transaction.commit().await.map_err(map_sqlx_error)?;
    // @NOTE: read last and on its own, so that a failure costs only the sizes.
    let sizes = sizes(pool, relation).await.unwrap_or_default();
    let indexes = rows
        .iter()
        .map(|row| index_detail(row, &sizes))
        .collect::<Result<_, _>>()?;
    Ok(Details::Indexes(indexes))
}

async fn sizes(pool: &PgPool, relation: &Relation) -> Result<HashMap<String, u64>, CoreError> {
    let mut transaction = begin_read(pool).await?;
    let rows = sqlx::query(SIZES_SQL)
        .bind(relation.oid)
        .fetch_all(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
    transaction.commit().await.map_err(map_sqlx_error)?;
    rows.iter()
        .map(|row| {
            let bytes: i64 = column(row, "bytes")?;
            Ok((column(row, "name")?, u64::try_from(bytes).unwrap_or(0)))
        })
        .collect()
}

fn index_detail(row: &PgRow, sizes: &HashMap<String, u64>) -> Result<IndexDetail, CoreError> {
    let name: String = column(row, "name")?;
    let key_count: i32 = column(row, "key_count")?;
    let mut key_names: Vec<String> = column(row, "columns")?;
    let included = key_names.split_off(usize::try_from(key_count).unwrap_or(0));
    let descending: Vec<bool> = column(row, "descending")?;
    let columns = key_names
        .into_iter()
        .zip(descending)
        .map(|(expression, descending)| IndexColumn {
            expression: Some(expression),
            descending,
        })
        .collect();
    let valid: bool = column(row, "indisvalid")?;
    let backs = match column::<Option<String>>(row, "backs")? {
        Some(_) => match letter(row, "backs")? {
            'p' => Some(IndexKeyKind::Primary),
            'u' => Some(IndexKeyKind::Unique),
            _ => Some(IndexKeyKind::Exclusion),
        },
        None => None,
    };
    let condition: Option<String> = column(row, "condition")?;
    Ok(IndexDetail {
        columns,
        unique: column(row, "indisunique")?,
        method: column(row, "method")?,
        condition: condition.map(IndexCondition::Text),
        included,
        size_bytes: sizes.get(&name).copied(),
        states: if valid {
            Vec::new()
        } else {
            vec![IndexState::Invalid]
        },
        backs,
        comment: column(row, "comment")?,
        definition: column(row, "definition")?,
        name,
    })
}
