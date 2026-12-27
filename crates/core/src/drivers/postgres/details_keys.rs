//! Keys of a table and the foreign keys that point at it (docs/PROJECT.md 19.2).

use dbased_commands::{
    Details, KeyDetail, KeyKind, KeyState, ReferenceDetail, ReferentialAction, TableName,
};
use sqlx::PgConnection;
use sqlx::postgres::{PgPool, PgRow};

use super::details::{Relation, begin_read, column, letter};
use super::errors::map_sqlx_error;
use crate::CoreError;

// @NOTE: a foreign key to a partitioned table has a clone per partition on the same table.
// @NOTE: `conenforced` and `conperiod` exist only from Postgres 18 and 17, hence the look into
// the row as JSON.
const OWN_SQL: &str = "\
    SELECT c.contype::text AS kind, c.conname::text AS name, c.convalidated, \
        COALESCE(to_jsonb(c) ->> 'conenforced', 'true') = 'true' AS enforced, \
        COALESCE(to_jsonb(c) ->> 'conperiod', 'false') = 'true' AS temporal, \
        ARRAY(SELECT a.attname::text FROM unnest(c.conkey) WITH ORDINALITY k(attnum, place) \
            JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.attnum \
            ORDER BY k.place) AS columns, \
        n.nspname::text AS target_schema, t.relname::text AS target_name, \
        ARRAY(SELECT a.attname::text FROM unnest(c.confkey) WITH ORDINALITY k(attnum, place) \
            JOIN pg_attribute a ON a.attrelid = c.confrelid AND a.attnum = k.attnum \
            ORDER BY k.place) AS target_columns, \
        c.confupdtype::text AS on_update, c.confdeltype::text AS on_delete, \
        CASE c.contype WHEN 'c' THEN pg_get_expr(c.conbin, c.conrelid, true) \
            WHEN 'x' THEN pg_get_constraintdef(c.oid, true) END AS condition \
    FROM pg_constraint c \
    LEFT JOIN pg_class t ON t.oid = c.confrelid \
    LEFT JOIN pg_namespace n ON n.oid = t.relnamespace \
    WHERE c.conrelid = $1 AND c.contype IN ('p', 'u', 'f', 'c', 'x') \
        AND NOT EXISTS (SELECT 1 FROM pg_constraint p \
            WHERE p.oid = c.conparentid AND p.conrelid = c.conrelid) \
    ORDER BY array_position(ARRAY['p', 'u', 'f', 'c', 'x'], c.contype::text), c.conname";

const REFERENCES_SQL: &str = "\
    SELECT n.nspname::text AS schema, t.relname::text AS table, c.conname::text AS name, \
        ARRAY(SELECT a.attname::text FROM unnest(c.conkey) WITH ORDINALITY k(attnum, place) \
            JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.attnum \
            ORDER BY k.place) AS columns, \
        ARRAY(SELECT a.attname::text FROM unnest(c.confkey) WITH ORDINALITY k(attnum, place) \
            JOIN pg_attribute a ON a.attrelid = c.confrelid AND a.attnum = k.attnum \
            ORDER BY k.place) AS referenced_columns, \
        c.confupdtype::text AS on_update, c.confdeltype::text AS on_delete \
    FROM pg_constraint c \
    JOIN pg_class t ON t.oid = c.conrelid \
    JOIN pg_namespace n ON n.oid = t.relnamespace \
    WHERE c.contype = 'f' AND c.confrelid = $1 AND c.conparentid = 0 \
    ORDER BY n.nspname, t.relname, c.conname";

pub(super) async fn load(pool: &PgPool, relation: &Relation) -> Result<Details, CoreError> {
    let mut transaction = begin_read(pool).await?;
    let own = own_keys(&mut transaction, relation).await?;
    let referenced_by = references(&mut transaction, relation).await?;
    transaction.commit().await.map_err(map_sqlx_error)?;
    Ok(Details::Keys {
        own,
        referenced_by,
        limits: Vec::new(),
    })
}

async fn own_keys(
    connection: &mut PgConnection,
    relation: &Relation,
) -> Result<Vec<KeyDetail>, CoreError> {
    let rows = sqlx::query(OWN_SQL)
        .bind(relation.oid)
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)?;
    rows.iter().map(key_detail).collect()
}

fn key_detail(row: &PgRow) -> Result<KeyDetail, CoreError> {
    let kind = match letter(row, "kind")? {
        'p' => KeyKind::Primary,
        'u' => KeyKind::Unique,
        'f' => KeyKind::Foreign {
            target: TableName {
                schema: column(row, "target_schema")?,
                name: column(row, "target_name")?,
            },
            target_columns: column(row, "target_columns")?,
            on_update: action(letter(row, "on_update")?),
            on_delete: action(letter(row, "on_delete")?),
        },
        'c' => KeyKind::Check {
            condition: column(row, "condition")?,
        },
        _ => KeyKind::Exclusion {
            condition: column(row, "condition")?,
        },
    };
    let mut states = Vec::new();
    // @NOTE: the server never counts one that is not enforced as validated.
    if !column::<bool>(row, "enforced")? {
        states.push(KeyState::NotEnforced);
    } else if !column::<bool>(row, "convalidated")? {
        states.push(KeyState::NotValidated);
    }
    if column(row, "temporal")? {
        states.push(KeyState::Temporal);
    }
    Ok(KeyDetail {
        kind,
        name: column(row, "name")?,
        columns: column(row, "columns")?,
        states,
    })
}

async fn references(
    connection: &mut PgConnection,
    relation: &Relation,
) -> Result<Vec<ReferenceDetail>, CoreError> {
    let rows = sqlx::query(REFERENCES_SQL)
        .bind(relation.oid)
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)?;
    rows.iter().map(reference_detail).collect()
}

fn reference_detail(row: &PgRow) -> Result<ReferenceDetail, CoreError> {
    Ok(ReferenceDetail {
        table: TableName {
            schema: column(row, "schema")?,
            name: column(row, "table")?,
        },
        name: column(row, "name")?,
        columns: column(row, "columns")?,
        referenced_columns: column(row, "referenced_columns")?,
        on_update: action(letter(row, "on_update")?),
        on_delete: action(letter(row, "on_delete")?),
    })
}

fn action(code: char) -> ReferentialAction {
    match code {
        'r' => ReferentialAction::Restrict,
        'c' => ReferentialAction::Cascade,
        'n' => ReferentialAction::SetNull,
        'd' => ReferentialAction::SetDefault,
        _ => ReferentialAction::NoAction,
    }
}
