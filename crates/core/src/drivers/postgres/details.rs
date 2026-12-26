//! The lists of a table or view (docs/PROJECT.md Part 19).

use dbased_commands::{DetailObject, DetailSection, DetailUnavailable, Details, TableName};
use sqlx::postgres::{PgPool, PgRow};
use sqlx::{Postgres, Row as _, Transaction};

use super::errors::map_sqlx_error;
use super::{details_columns, details_indexes, details_keys, details_triggers};
use crate::{CoreError, DatabaseErrorInfo};

const UNDEFINED_TABLE: &str = "42P01";

/// The most a read waits for another session's lock (19.7).
pub(super) const LOCK_TIMEOUT: &str = "SET LOCAL lock_timeout = '2s'";

/// A table or view as the catalog knows it.
pub(super) struct Relation {
    pub oid: sqlx::postgres::types::Oid,
    pub kind: char,
    pub is_partition: bool,
}

impl Relation {
    pub fn is_view(&self) -> bool {
        matches!(self.kind, 'v' | 'm')
    }
}

pub(super) async fn details(
    pool: &PgPool,
    object: &DetailObject,
    section: DetailSection,
) -> Result<Details, CoreError> {
    let DetailObject::Relation(table) = object else {
        return Err(CoreError::NotImplemented("routine details"));
    };
    let relation = find_relation(pool, table).await?;
    let not_applicable = Details::Unavailable(DetailUnavailable::NotApplicable);
    match section {
        DetailSection::Columns => details_columns::load(pool, &relation).await,
        DetailSection::Indexes if relation.kind == 'v' => Ok(not_applicable),
        DetailSection::Indexes => details_indexes::load(pool, &relation).await,
        DetailSection::Keys if relation.is_view() => Ok(not_applicable),
        DetailSection::Keys => details_keys::load(pool, &relation).await,
        // @NOTE: a materialized view cannot have triggers.
        DetailSection::Triggers if relation.kind == 'm' => Ok(not_applicable),
        DetailSection::Triggers => details_triggers::load(pool, &relation).await,
        DetailSection::Ddl => Err(CoreError::NotImplemented("ddl")),
    }
}

// @NOTE: a plain join, because `'name'::regclass` fails without `USAGE` on the schema.
pub(super) async fn find_relation(pool: &PgPool, table: &TableName) -> Result<Relation, CoreError> {
    let row = sqlx::query(
        "SELECT c.oid, c.relkind::text AS kind, c.relispartition \
         FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = $1 AND c.relname = $2 AND c.relkind IN ('r', 'p', 'v', 'm')",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_optional(pool)
    .await
    .map_err(map_sqlx_error)?;
    let Some(row) = row else {
        return Err(missing(format!(
            "the table \"{}\".\"{}\" does not exist",
            table.schema, table.name
        )));
    };
    Ok(Relation {
        oid: column(&row, "oid")?,
        kind: letter(&row, "kind")?,
        is_partition: column(&row, "relispartition")?,
    })
}

pub(super) fn missing(message: String) -> CoreError {
    CoreError::Database(DatabaseErrorInfo::new(UNDEFINED_TABLE, message))
}

/// A read-only transaction that gives up on a lock instead of waiting for it.
pub(super) async fn begin_read(pool: &PgPool) -> Result<Transaction<'static, Postgres>, CoreError> {
    let mut transaction = pool
        .begin_with("BEGIN READ ONLY")
        .await
        .map_err(map_sqlx_error)?;
    sqlx::query(LOCK_TIMEOUT)
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
    Ok(transaction)
}

pub(super) fn column<'r, T>(row: &'r PgRow, name: &str) -> Result<T, CoreError>
where
    T: sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
{
    row.try_get(name).map_err(map_sqlx_error)
}

/// A one-letter catalog code, cast to text by the query.
pub(super) fn letter(row: &PgRow, name: &str) -> Result<char, CoreError> {
    let text: String = column(row, name)?;
    Ok(text.chars().next().unwrap_or(' '))
}
