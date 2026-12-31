//! Indexes, and the keys and checks on both sides of a table (docs/PROJECT.md 19.2).

use dbased_commands::{
    DetailLimit, Details, IndexColumn, IndexDetail, IndexKeyKind, IndexState, KeyDetail, KeyKind,
    KeyState, ReferenceDetail, ReferentialAction, TableName,
};
use sqlx::MySqlConnection;

use super::details_text::{non_empty, unescape_expression};
use super::errors::map_sqlx_error;
use crate::{CoreError, TableRef};

/// Index, unique, column, prefix length, direction, method, comment, visible and expression.
type IndexRecord = (
    String,
    bool,
    Option<String>,
    Option<u64>,
    Option<String>,
    String,
    String,
    bool,
    Option<String>,
);

pub(super) async fn indexes(
    connection: &mut MySqlConnection,
    table: &TableRef,
) -> Result<Details, CoreError> {
    Ok(Details::Indexes(read_indexes(connection, table).await?))
}

/// The primary key first, then by name.
async fn read_indexes(
    connection: &mut MySqlConnection,
    table: &TableRef,
) -> Result<Vec<IndexDetail>, CoreError> {
    let records = sqlx::query_as::<_, IndexRecord>(
        "SELECT CAST(INDEX_NAME AS CHAR), NON_UNIQUE = 0, CAST(COLUMN_NAME AS CHAR), \
             CAST(SUB_PART AS UNSIGNED), CAST(COLLATION AS CHAR), CAST(INDEX_TYPE AS CHAR), \
             CAST(INDEX_COMMENT AS CHAR), IS_VISIBLE = 'YES', CAST(EXPRESSION AS CHAR) \
         FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
         ORDER BY INDEX_NAME <> 'PRIMARY', INDEX_NAME, SEQ_IN_INDEX",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_all(connection)
    .await
    .map_err(map_sqlx_error)?;
    Ok(records
        .chunk_by(|left, right| left.0 == right.0)
        .filter_map(index_detail)
        .collect())
}

fn index_detail(parts: &[IndexRecord]) -> Option<IndexDetail> {
    let (name, unique, .., method, comment, visible, _) = parts.first()?;
    let backs = match (name.as_str(), unique) {
        ("PRIMARY", _) => Some(IndexKeyKind::Primary),
        (_, true) => Some(IndexKeyKind::Unique),
        (_, false) => None,
    };
    Some(IndexDetail {
        name: name.clone(),
        columns: parts.iter().map(index_column).collect(),
        unique: *unique,
        method: Some(method.clone()),
        condition: None,
        included: Vec::new(),
        size_bytes: None,
        states: if *visible {
            Vec::new()
        } else {
            vec![IndexState::Invisible]
        },
        backs,
        comment: non_empty(comment.clone()),
        definition: None,
    })
}

fn index_column(part: &IndexRecord) -> IndexColumn {
    let (_, _, column, prefix, direction, method, _, _, expression) = part;
    let expression = match (column, prefix) {
        // @NOTE: a spatial index reports a prefix length that nobody wrote.
        (Some(column), Some(length)) if method != "SPATIAL" => Some(format!("{column}({length})")),
        (Some(column), _) => Some(column.clone()),
        (None, _) => expression.as_deref().map(unescape_expression),
    };
    IndexColumn {
        expression,
        descending: direction.as_deref() == Some("D"),
    }
}

pub(super) async fn keys(
    connection: &mut MySqlConnection,
    table: &TableRef,
) -> Result<Details, CoreError> {
    let indexes = read_indexes(connection, table).await?;
    let mut own: Vec<KeyDetail> = indexes.iter().filter_map(index_key).collect();
    let foreign = foreign_keys(connection, FOREIGN_KEYS_OF, table).await?;
    own.extend(foreign.into_iter().map(own_foreign_key));
    own.extend(checks(connection, table).await?);
    let referenced_by = foreign_keys(connection, FOREIGN_KEYS_TO, table)
        .await?
        .into_iter()
        .map(reference)
        .collect();
    Ok(Details::Keys {
        own,
        referenced_by,
        limits: vec![DetailLimit::OnlyVisibleTables],
    })
}

fn index_key(index: &IndexDetail) -> Option<KeyDetail> {
    let kind = match index.backs? {
        IndexKeyKind::Primary => KeyKind::Primary,
        IndexKeyKind::Unique => KeyKind::Unique,
        IndexKeyKind::Exclusion => return None,
    };
    Some(KeyDetail {
        kind,
        name: Some(index.name.clone()),
        columns: index
            .columns
            .iter()
            .filter_map(|column| column.expression.clone())
            .collect(),
        states: Vec::new(),
    })
}

macro_rules! foreign_keys_where {
    ($condition:literal) => {
        concat!(
            "SELECT CAST(k.CONSTRAINT_NAME AS CHAR), CAST(k.TABLE_SCHEMA AS CHAR), \
                 CAST(k.TABLE_NAME AS CHAR), CAST(k.COLUMN_NAME AS CHAR), \
                 CAST(k.REFERENCED_TABLE_SCHEMA AS CHAR), \
                 CAST(k.REFERENCED_TABLE_NAME AS CHAR), \
                 CAST(k.REFERENCED_COLUMN_NAME AS CHAR), CAST(r.UPDATE_RULE AS CHAR), \
                 CAST(r.DELETE_RULE AS CHAR) \
             FROM information_schema.KEY_COLUMN_USAGE k \
             JOIN information_schema.REFERENTIAL_CONSTRAINTS r \
                 ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA \
                 AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME AND r.TABLE_NAME = k.TABLE_NAME \
             WHERE ",
            $condition,
            " ORDER BY k.TABLE_SCHEMA, k.TABLE_NAME, k.CONSTRAINT_NAME, k.ORDINAL_POSITION"
        )
    };
}

const FOREIGN_KEYS_OF: &str = foreign_keys_where!(
    "k.TABLE_SCHEMA = ? AND k.TABLE_NAME = ? AND k.REFERENCED_TABLE_NAME IS NOT NULL"
);
const FOREIGN_KEYS_TO: &str =
    foreign_keys_where!("k.REFERENCED_TABLE_SCHEMA = ? AND k.REFERENCED_TABLE_NAME = ?");

type ForeignKeyRecord = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
);

struct ForeignKey {
    name: String,
    table: TableName,
    columns: Vec<String>,
    target: TableName,
    target_columns: Vec<String>,
    on_update: ReferentialAction,
    on_delete: ReferentialAction,
}

async fn foreign_keys(
    connection: &mut MySqlConnection,
    query: &'static str,
    table: &TableRef,
) -> Result<Vec<ForeignKey>, CoreError> {
    let records = sqlx::query_as::<_, ForeignKeyRecord>(query)
        .bind(&table.schema)
        .bind(&table.name)
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)?;
    // @NOTE: a constraint name is unique within a schema only.
    Ok(records
        .chunk_by(|left, right| (&left.0, &left.1, &left.2) == (&right.0, &right.1, &right.2))
        .filter_map(foreign_key)
        .collect())
}

fn foreign_key(parts: &[ForeignKeyRecord]) -> Option<ForeignKey> {
    let (name, schema, table, _, target_schema, target_table, _, on_update, on_delete) =
        parts.first()?;
    Some(ForeignKey {
        name: name.clone(),
        table: TableName {
            schema: schema.clone(),
            name: table.clone(),
        },
        columns: parts.iter().map(|part| part.3.clone()).collect(),
        target: TableName {
            schema: target_schema.clone(),
            name: target_table.clone(),
        },
        target_columns: parts.iter().map(|part| part.6.clone()).collect(),
        on_update: action(on_update),
        on_delete: action(on_delete),
    })
}

fn action(rule: &str) -> ReferentialAction {
    match rule {
        "RESTRICT" => ReferentialAction::Restrict,
        "CASCADE" => ReferentialAction::Cascade,
        "SET NULL" => ReferentialAction::SetNull,
        "SET DEFAULT" => ReferentialAction::SetDefault,
        _ => ReferentialAction::NoAction,
    }
}

fn own_foreign_key(key: ForeignKey) -> KeyDetail {
    KeyDetail {
        kind: KeyKind::Foreign {
            target: key.target,
            target_columns: key.target_columns,
            on_update: key.on_update,
            on_delete: key.on_delete,
        },
        name: Some(key.name),
        columns: key.columns,
        states: Vec::new(),
    }
}

fn reference(key: ForeignKey) -> ReferenceDetail {
    ReferenceDetail {
        table: key.table,
        name: Some(key.name),
        columns: key.columns,
        referenced_columns: key.target_columns,
        on_update: key.on_update,
        on_delete: key.on_delete,
    }
}

async fn checks(
    connection: &mut MySqlConnection,
    table: &TableRef,
) -> Result<Vec<KeyDetail>, CoreError> {
    let rows = sqlx::query_as::<_, (String, String, bool)>(
        "SELECT CAST(t.CONSTRAINT_NAME AS CHAR), CAST(c.CHECK_CLAUSE AS CHAR), t.ENFORCED = 'YES' \
         FROM information_schema.TABLE_CONSTRAINTS t \
         JOIN information_schema.CHECK_CONSTRAINTS c \
             ON c.CONSTRAINT_SCHEMA = t.CONSTRAINT_SCHEMA \
             AND c.CONSTRAINT_NAME = t.CONSTRAINT_NAME \
         WHERE t.TABLE_SCHEMA = ? AND t.TABLE_NAME = ? AND t.CONSTRAINT_TYPE = 'CHECK' \
         ORDER BY t.CONSTRAINT_NAME",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_all(connection)
    .await
    .map_err(map_sqlx_error)?;
    Ok(rows
        .into_iter()
        .map(|(name, clause, enforced)| KeyDetail {
            kind: KeyKind::Check {
                condition: unescape_expression(&clause),
            },
            name: Some(name),
            columns: Vec::new(),
            states: if enforced {
                Vec::new()
            } else {
                vec![KeyState::NotEnforced]
            },
        })
        .collect())
}
