//! Columns and the summary line (docs/PROJECT.md 19.2).

use dbased_commands::{
    ColumnDetail, ColumnExtra, Details, ObjectSize, ObjectSummary, RelationKind, RowEstimate,
};
use sqlx::PgConnection;
use sqlx::postgres::{PgPool, PgRow};

use super::details::{Relation, begin_read, column, letter};
use super::errors::map_sqlx_error;
use crate::CoreError;

// @NOTE: a default names no column, so it is printed without the relation: with it the server
// gathers the names of all columns on each call, which takes seconds on a very wide table.
const COLUMNS_SQL: &str = "\
    SELECT row_number() OVER (ORDER BY a.attnum) AS position, a.attname::text AS name, \
        format_type(a.atttypid, a.atttypmod) AS type_name, NOT a.attnotnull AS nullable, \
        CASE WHEN a.attgenerated = '' THEN pg_get_expr(d.adbin, 0, true) END AS default, \
        CASE WHEN a.attgenerated <> '' THEN pg_get_expr(d.adbin, d.adrelid, true) END AS generated, \
        a.attgenerated::text AS generation, a.attidentity::text AS identity, \
        EXISTS (SELECT 1 FROM pg_constraint k WHERE k.conrelid = a.attrelid \
            AND k.contype = 'n' AND NOT k.convalidated \
            AND a.attnum = ANY (k.conkey)) AS not_null_unproven, \
        EXISTS (SELECT 1 FROM pg_constraint k WHERE k.conrelid = a.attrelid \
            AND k.contype = 'p' AND a.attnum = ANY (k.conkey)) AS primary_key, \
        EXISTS (SELECT 1 FROM pg_constraint k WHERE k.conrelid = a.attrelid \
            AND k.contype = 'f' AND a.attnum = ANY (k.conkey)) AS foreign_key, \
        CASE WHEN a.attcollation <> t.typcollation THEN co.collname::text END AS collation, \
        col_description(a.attrelid, a.attnum) AS comment \
    FROM pg_attribute a \
    JOIN pg_type t ON t.oid = a.atttypid \
    LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
    LEFT JOIN pg_collation co ON co.oid = a.attcollation \
    WHERE a.attrelid = $1 AND a.attnum > 0 AND NOT a.attisdropped \
    ORDER BY a.attnum";

// @NOTE: not `pg_partition_tree`, which locks every partition and would wait for any of them.
macro_rules! with_leaves {
    ($query:literal) => {
        concat!(
            "WITH RECURSIVE tree AS (SELECT $1 AS oid \
                 UNION ALL SELECT i.inhrelid FROM pg_inherits i \
                     JOIN tree t ON t.oid = i.inhparent \
                     JOIN pg_class p ON p.oid = t.oid AND p.relkind = 'p'), \
             leaves AS (SELECT l.oid, l.reltuples FROM tree t \
                 JOIN pg_class l ON l.oid = t.oid AND l.relkind <> 'p') ",
            $query
        )
    };
}

// @NOTE: only a partitioned table is the sum of its leaves; `reltuples` is -1 until analyzed.
const SUMMARY_SQL: &str = with_leaves!(
    "SELECT obj_description(c.oid, 'pg_class') AS comment, \
        pg_get_userbyid(c.relowner)::text AS owner, \
        (SELECT count(*) FROM pg_inherits i JOIN pg_class p ON p.oid = i.inhrelid \
            WHERE i.inhparent = c.oid AND p.relispartition) AS partitions, \
        CASE WHEN c.relkind = 'p' THEN \
            (SELECT CASE WHEN bool_or(reltuples < 0) THEN -1 \
                    ELSE COALESCE(sum(reltuples), 0) END::float8 FROM leaves) \
            ELSE c.reltuples::float8 END AS rows \
    FROM pg_class c WHERE c.oid = $1"
);

const SIZE_SQL: &str = with_leaves!(
    "SELECT COALESCE(sum(pg_table_size(oid)), 0)::int8 AS table_bytes, \
        COALESCE(sum(pg_indexes_size(oid)), 0)::int8 AS index_bytes FROM leaves"
);

pub(super) async fn load(pool: &PgPool, relation: &Relation) -> Result<Details, CoreError> {
    let mut transaction = begin_read(pool).await?;
    let columns = columns(&mut transaction, relation).await?;
    let mut summary = summary(&mut transaction, relation).await?;
    transaction.commit().await.map_err(map_sqlx_error)?;
    if relation.kind != 'v' {
        // @NOTE: read last and on its own, so that a failure costs only the size.
        summary.size = size(pool, relation).await.ok();
    }
    Ok(Details::Columns { summary, columns })
}

async fn columns(
    connection: &mut PgConnection,
    relation: &Relation,
) -> Result<Vec<ColumnDetail>, CoreError> {
    let rows = sqlx::query(COLUMNS_SQL)
        .bind(relation.oid)
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)?;
    rows.iter().map(column_detail).collect()
}

fn column_detail(row: &PgRow) -> Result<ColumnDetail, CoreError> {
    let position: i64 = column(row, "position")?;
    Ok(ColumnDetail {
        position: u32::try_from(position).unwrap_or(u32::MAX),
        name: column(row, "name")?,
        type_name: column(row, "type_name")?,
        nullable: column(row, "nullable")?,
        default: column(row, "default")?,
        primary_key: column(row, "primary_key")?,
        foreign_key: column(row, "foreign_key")?,
        extras: extras(row)?,
        collation: column(row, "collation")?,
        comment: column(row, "comment")?,
    })
}

fn extras(row: &PgRow) -> Result<Vec<ColumnExtra>, CoreError> {
    let mut extras = Vec::new();
    match letter(row, "identity")? {
        'a' => extras.push(ColumnExtra::IdentityAlways),
        'd' => extras.push(ColumnExtra::IdentityByDefault),
        _ => {}
    }
    let generation = letter(row, "generation")?;
    if generation != ' ' {
        extras.push(ColumnExtra::Generated {
            expression: column(row, "generated")?,
            stored: generation == 's',
        });
    }
    if column(row, "not_null_unproven")? {
        extras.push(ColumnExtra::NotNullNotValidated);
    }
    Ok(extras)
}

async fn summary(
    connection: &mut PgConnection,
    relation: &Relation,
) -> Result<ObjectSummary, CoreError> {
    let row = sqlx::query(SUMMARY_SQL)
        .bind(relation.oid)
        .fetch_one(connection)
        .await
        .map_err(map_sqlx_error)?;
    let partitions: i64 = column(&row, "partitions")?;
    let rows: f64 = column(&row, "rows")?;
    let rows = match relation.kind {
        'v' => RowEstimate::Unknown,
        _ if rows < 0.0 => RowEstimate::NotAnalyzed,
        _ => RowEstimate::About(rows.round() as u64),
    };
    Ok(ObjectSummary {
        kind: kind_of(relation),
        comment: column(&row, "comment")?,
        owner: column(&row, "owner")?,
        engine: None,
        partitions: u64::try_from(partitions).unwrap_or(0),
        size: None,
        rows,
    })
}

fn kind_of(relation: &Relation) -> RelationKind {
    match relation.kind {
        'v' => RelationKind::View,
        'm' => RelationKind::MaterializedView,
        'p' => RelationKind::Partitioned,
        _ if relation.is_partition => RelationKind::Partition,
        _ => RelationKind::Table,
    }
}

async fn size(pool: &PgPool, relation: &Relation) -> Result<ObjectSize, CoreError> {
    let mut transaction = begin_read(pool).await?;
    let row = sqlx::query(SIZE_SQL)
        .bind(relation.oid)
        .fetch_one(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
    transaction.commit().await.map_err(map_sqlx_error)?;
    let table_bytes: i64 = column(&row, "table_bytes")?;
    let index_bytes: i64 = column(&row, "index_bytes")?;
    Ok(ObjectSize {
        table_bytes: u64::try_from(table_bytes).unwrap_or(0),
        index_bytes: u64::try_from(index_bytes).unwrap_or(0),
        exact: true,
    })
}
