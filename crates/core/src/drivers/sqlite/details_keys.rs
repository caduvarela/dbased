//! Indexes and keys, from the pragmas only: the text is never read to guess what they do not
//! report (docs/PROJECT.md 19.2).

use dbased_commands::{
    DetailLimit, Details, IndexColumn, IndexCondition, IndexDetail, IndexKeyKind, KeyDetail,
    KeyKind, ReferenceDetail, ReferentialAction, TableName,
};
use sqlx::Row as _;
use sqlx::sqlite::{SqlitePool, SqliteRow};

use super::browse::MAIN_SCHEMA;
use super::errors::map_sqlx_error;
use crate::{CoreError, TableRef};

/// The column number `index_xinfo` gives to the rowid.
const ROWID_COLUMN: i64 = -1;

const INDEXES_SQL: &str = "SELECT l.name, l.\"unique\", l.origin, l.partial, s.sql, x.cid, \
     x.name AS column_name, x.\"desc\" \
     FROM pragma_index_list(?1, ?2) AS l, pragma_index_xinfo(l.name, ?2) AS x \
     LEFT JOIN main.sqlite_schema AS s ON s.type = 'index' AND s.name = l.name \
     WHERE x.key = 1 ORDER BY l.name, x.seqno";

pub(super) async fn indexes(pool: &SqlitePool, table: &TableRef) -> Result<Details, CoreError> {
    let rows = sqlx::query(INDEXES_SQL)
        .bind(&table.name)
        .bind(&table.schema)
        .fetch_all(pool)
        .await
        .map_err(map_sqlx_error)?;
    let mut indexes: Vec<IndexDetail> = Vec::new();
    for row in &rows {
        let name: String = read(row, "name")?;
        if indexes.last().is_none_or(|index| index.name != name) {
            indexes.push(index_of(row, name)?);
        }
        if let Some(index) = indexes.last_mut() {
            index.columns.push(index_column(row)?);
        }
    }
    Ok(Details::Indexes(indexes))
}

/// The index without its columns.
fn index_of(row: &SqliteRow, name: String) -> Result<IndexDetail, CoreError> {
    let origin: String = read(row, "origin")?;
    let partial: bool = read(row, "partial")?;
    Ok(IndexDetail {
        name,
        columns: Vec::new(),
        unique: read(row, "unique")?,
        method: None,
        condition: partial.then_some(IndexCondition::NotReported),
        included: Vec::new(),
        size_bytes: None,
        states: Vec::new(),
        backs: match origin.as_str() {
            "pk" => Some(IndexKeyKind::Primary),
            "u" => Some(IndexKeyKind::Unique),
            _ => None,
        },
        comment: None,
        definition: read(row, "sql")?,
    })
}

fn index_column(row: &SqliteRow) -> Result<IndexColumn, CoreError> {
    let name: Option<String> = read(row, "column_name")?;
    let number: i64 = read(row, "cid")?;
    Ok(IndexColumn {
        // @NOTE: an expression has neither a name nor a column number.
        expression: name.or_else(|| (number == ROWID_COLUMN).then(|| "rowid".to_owned())),
        descending: read(row, "desc")?,
    })
}

fn read<'row, T>(row: &'row SqliteRow, column: &str) -> Result<T, CoreError>
where
    T: sqlx::Decode<'row, sqlx::Sqlite> + sqlx::Type<sqlx::Sqlite>,
{
    row.try_get(column).map_err(map_sqlx_error)
}

pub(super) async fn keys(pool: &SqlitePool, table: &TableRef) -> Result<Details, CoreError> {
    let mut own = Vec::new();
    let primary = primary_columns(pool, &table.name).await?;
    if !primary.is_empty() {
        own.push(key(KeyKind::Primary, primary));
    }
    for columns in unique_constraints(pool, table).await? {
        own.push(key(KeyKind::Unique, columns));
    }
    own.extend(foreign_keys(pool, table).await?);
    Ok(Details::Keys {
        own,
        referenced_by: referenced_by(pool, table).await?,
        limits: vec![DetailLimit::ChecksOnlyInDdl],
    })
}

fn key(kind: KeyKind, columns: Vec<String>) -> KeyDetail {
    KeyDetail {
        kind,
        name: None,
        columns,
        states: Vec::new(),
    }
}

/// In key order; empty when the table has none or does not exist.
async fn primary_columns(pool: &SqlitePool, table: &str) -> Result<Vec<String>, CoreError> {
    sqlx::query_scalar("SELECT name FROM pragma_table_xinfo(?, ?) WHERE pk > 0 ORDER BY pk")
        .bind(table)
        .bind(MAIN_SCHEMA)
        .fetch_all(pool)
        .await
        .map_err(map_sqlx_error)
}

/// The columns of each `UNIQUE` constraint, as declared. A unique index made by `CREATE INDEX`
/// is not a constraint and stays in Indexes.
async fn unique_constraints(
    pool: &SqlitePool,
    table: &TableRef,
) -> Result<Vec<Vec<String>>, CoreError> {
    // @NOTE: SQLite lists the last declared one first.
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT l.name, x.name FROM pragma_index_list(?1, ?2) AS l, \
         pragma_index_xinfo(l.name, ?2) AS x \
         WHERE l.origin = 'u' AND x.key = 1 ORDER BY l.seq DESC, x.seqno",
    )
    .bind(&table.name)
    .bind(&table.schema)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(rows
        .chunk_by(|left, right| left.0 == right.0)
        .map(|index| index.iter().map(|(_, column)| column.clone()).collect())
        .collect())
}

/// One column of a foreign key, as `foreign_key_list` reports it.
struct ForeignKeyPart {
    source: String,
    id: i64,
    target: String,
    source_column: String,
    /// `None` when the declaration names no target columns.
    target_column: Option<String>,
    on_update: String,
    on_delete: String,
}

/// A whole foreign key.
struct ForeignKey {
    source: String,
    target: String,
    columns: Vec<String>,
    target_columns: Vec<String>,
    on_update: ReferentialAction,
    on_delete: ReferentialAction,
}

// @NOTE: SQLite numbers the last declared foreign key 0, hence the descending order.
const OWN_FOREIGN_KEYS_SQL: &str = "SELECT ?1 AS source, id, \"table\" AS target, \
     \"from\" AS source_column, \"to\" AS target_column, on_update, on_delete \
     FROM pragma_foreign_key_list(?1, 'main') ORDER BY id DESC, seq";

// @NOTE: there is no reverse lookup, so every table is asked. Virtual ones have no foreign keys
// and asking one fails when its module is missing.
const REFERENCES_SQL: &str = "SELECT m.name AS source, f.id, f.\"table\" AS target, \
     f.\"from\" AS source_column, f.\"to\" AS target_column, f.on_update, f.on_delete \
     FROM main.sqlite_schema AS m, pragma_foreign_key_list(m.name, 'main') AS f \
     WHERE m.type = 'table' AND m.rootpage <> 0 AND f.\"table\" = ?1 COLLATE NOCASE \
     ORDER BY m.name, f.id DESC, f.seq";

async fn foreign_keys(pool: &SqlitePool, table: &TableRef) -> Result<Vec<KeyDetail>, CoreError> {
    let mut found = Vec::new();
    for foreign in read_foreign_keys(pool, OWN_FOREIGN_KEYS_SQL, &table.name).await? {
        let target = TableName {
            schema: table.schema.clone(),
            name: foreign.target,
        };
        let kind = KeyKind::Foreign {
            target,
            target_columns: foreign.target_columns,
            on_update: foreign.on_update,
            on_delete: foreign.on_delete,
        };
        found.push(key(kind, foreign.columns));
    }
    Ok(found)
}

async fn referenced_by(
    pool: &SqlitePool,
    table: &TableRef,
) -> Result<Vec<ReferenceDetail>, CoreError> {
    let foreign_keys = read_foreign_keys(pool, REFERENCES_SQL, &table.name).await?;
    Ok(foreign_keys
        .into_iter()
        .map(|foreign| ReferenceDetail {
            table: TableName {
                schema: table.schema.clone(),
                name: foreign.source,
            },
            name: None,
            columns: foreign.columns,
            referenced_columns: foreign.target_columns,
            on_update: foreign.on_update,
            on_delete: foreign.on_delete,
        })
        .collect())
}

fn foreign_key_part(row: &SqliteRow) -> Result<ForeignKeyPart, CoreError> {
    Ok(ForeignKeyPart {
        source: read(row, "source")?,
        id: read(row, "id")?,
        target: read(row, "target")?,
        source_column: read(row, "source_column")?,
        target_column: read(row, "target_column")?,
        on_update: read(row, "on_update")?,
        on_delete: read(row, "on_delete")?,
    })
}

async fn read_foreign_keys(
    pool: &SqlitePool,
    sql: &'static str,
    table: &str,
) -> Result<Vec<ForeignKey>, CoreError> {
    let rows = sqlx::query(sql)
        .bind(table)
        .fetch_all(pool)
        .await
        .map_err(map_sqlx_error)?;
    let parts: Vec<ForeignKeyPart> = rows
        .iter()
        .map(foreign_key_part)
        .collect::<Result<_, _>>()?;
    let mut found = Vec::new();
    for group in parts.chunk_by(|left, right| left.source == right.source && left.id == right.id) {
        if let Some(first) = group.first() {
            found.push(foreign_key(pool, first, group).await?);
        }
    }
    Ok(found)
}

/// Spells the target as the database does: the declaration may use another case, or leave the
/// columns out, which means the primary key.
async fn foreign_key(
    pool: &SqlitePool,
    first: &ForeignKeyPart,
    group: &[ForeignKeyPart],
) -> Result<ForeignKey, CoreError> {
    let target = stored_name(pool, &first.target).await?;
    let declared: Option<Vec<&String>> = group
        .iter()
        .map(|part| part.target_column.as_ref())
        .collect();
    let target_columns = match declared {
        Some(declared) => stored_columns(pool, &target, &declared).await?,
        None => {
            let primary = primary_columns(pool, &target).await?;
            // @NOTE: a key of another width is a mismatch; pairing its columns would be wrong.
            if primary.len() == group.len() {
                primary
            } else {
                Vec::new()
            }
        }
    };
    Ok(ForeignKey {
        source: first.source.clone(),
        target,
        columns: group
            .iter()
            .map(|part| part.source_column.clone())
            .collect(),
        target_columns,
        on_update: action(&first.on_update),
        on_delete: action(&first.on_delete),
    })
}

/// The name of the table or view, or the given one when there is none.
async fn stored_name(pool: &SqlitePool, name: &str) -> Result<String, CoreError> {
    let stored = sqlx::query_scalar::<_, String>(
        "SELECT name FROM main.sqlite_schema \
         WHERE type IN ('table', 'view') AND name = ? COLLATE NOCASE",
    )
    .bind(name)
    .fetch_optional(pool)
    .await
    .map_err(map_sqlx_error)?;
    Ok(stored.unwrap_or_else(|| name.to_owned()))
}

async fn stored_columns(
    pool: &SqlitePool,
    table: &str,
    declared: &[&String],
) -> Result<Vec<String>, CoreError> {
    let stored = sqlx::query_scalar::<_, String>("SELECT name FROM pragma_table_xinfo(?, ?)")
        .bind(table)
        .bind(MAIN_SCHEMA)
        .fetch_all(pool)
        .await
        .map_err(map_sqlx_error)?;
    Ok(declared
        .iter()
        .map(|name| {
            stored
                .iter()
                .find(|column| column.eq_ignore_ascii_case(name))
                .unwrap_or(name)
                .clone()
        })
        .collect())
}

fn action(reported: &str) -> ReferentialAction {
    match reported {
        "RESTRICT" => ReferentialAction::Restrict,
        "CASCADE" => ReferentialAction::Cascade,
        "SET NULL" => ReferentialAction::SetNull,
        "SET DEFAULT" => ReferentialAction::SetDefault,
        _ => ReferentialAction::NoAction,
    }
}
