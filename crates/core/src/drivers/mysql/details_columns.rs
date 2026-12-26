//! The columns of a table or view, and the summary shown above them (docs/PROJECT.md 19.2).

use std::collections::HashSet;

use dbased_commands::{
    ColumnDetail, ColumnExtra, Details, ObjectSize, ObjectSummary, RelationKind, RowEstimate,
};
use sqlx::MySqlConnection;

use super::browse::missing_table;
use super::details_text::{non_empty, quote_literal, unescape_expression};
use super::errors::map_sqlx_error;
use crate::{CoreError, TableRef};

pub(super) struct Relation {
    pub(super) is_view: bool,
    engine: Option<String>,
    rows: Option<u64>,
    table_bytes: Option<u64>,
    index_bytes: Option<u64>,
    comment: String,
    collation: Option<String>,
}

type RelationRecord = (
    String,
    Option<String>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
    String,
    Option<String>,
);

pub(super) async fn find_relation(
    connection: &mut MySqlConnection,
    table: &TableRef,
) -> Result<Relation, CoreError> {
    let found = sqlx::query_as::<_, RelationRecord>(
        "SELECT CAST(TABLE_TYPE AS CHAR), CAST(ENGINE AS CHAR), CAST(TABLE_ROWS AS UNSIGNED), \
             CAST(DATA_LENGTH AS UNSIGNED), CAST(INDEX_LENGTH AS UNSIGNED), \
             CAST(TABLE_COMMENT AS CHAR), CAST(TABLE_COLLATION AS CHAR) \
         FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_optional(connection)
    .await
    .map_err(map_sqlx_error)?;
    let Some((table_type, engine, rows, table_bytes, index_bytes, comment, collation)) = found
    else {
        return Err(missing_table(table));
    };
    Ok(Relation {
        is_view: table_type.ends_with("VIEW"),
        engine,
        rows,
        table_bytes,
        index_bytes,
        comment,
        collation,
    })
}

pub(super) async fn columns(
    connection: &mut MySqlConnection,
    table: &TableRef,
    relation: &Relation,
) -> Result<Details, CoreError> {
    let summary = summary(connection, table, relation).await?;
    let marks = key_marks(connection, table).await?;
    let records = sqlx::query_as::<_, ColumnRecord>(
        "SELECT CAST(ORDINAL_POSITION AS UNSIGNED), CAST(COLUMN_NAME AS CHAR), \
             CAST(COLUMN_TYPE AS CHAR), CAST(DATA_TYPE AS CHAR), IS_NULLABLE = 'YES', \
             CAST(COLUMN_DEFAULT AS CHAR), CAST(EXTRA AS CHAR), \
             CAST(GENERATION_EXPRESSION AS CHAR), CAST(COLLATION_NAME AS CHAR), \
             CAST(COLUMN_COMMENT AS CHAR) \
         FROM information_schema.COLUMNS \
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_all(connection)
    .await
    .map_err(map_sqlx_error)?;
    let columns = records
        .into_iter()
        .map(|record| column_detail(record, relation, &marks))
        .collect();
    Ok(Details::Columns { summary, columns })
}

async fn summary(
    connection: &mut MySqlConnection,
    table: &TableRef,
    relation: &Relation,
) -> Result<ObjectSummary, CoreError> {
    if relation.is_view {
        // @NOTE: the server writes `VIEW` as the comment of every view.
        return Ok(ObjectSummary {
            kind: RelationKind::View,
            comment: None,
            owner: None,
            engine: None,
            partitions: 0,
            size: None,
            rows: RowEstimate::Unknown,
        });
    }
    let partitions = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(DISTINCT PARTITION_NAME) FROM information_schema.PARTITIONS \
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_one(connection)
    .await
    .map_err(map_sqlx_error)?;
    let partitions = u64::try_from(partitions).unwrap_or_default();
    let kind = if partitions > 0 {
        RelationKind::Partitioned
    } else {
        RelationKind::Table
    };
    let size = relation.table_bytes.zip(relation.index_bytes);
    Ok(ObjectSummary {
        kind,
        comment: non_empty(relation.comment.clone()),
        owner: None,
        engine: relation.engine.clone(),
        partitions,
        size: size.map(|(table_bytes, index_bytes)| ObjectSize {
            table_bytes,
            index_bytes,
            exact: false,
        }),
        rows: relation
            .rows
            .map_or(RowEstimate::Unknown, RowEstimate::About),
    })
}

struct KeyMarks {
    primary: HashSet<String>,
    foreign: HashSet<String>,
}

async fn key_marks(
    connection: &mut MySqlConnection,
    table: &TableRef,
) -> Result<KeyMarks, CoreError> {
    let rows = sqlx::query_as::<_, (String, bool, bool)>(
        "SELECT CAST(COLUMN_NAME AS CHAR), CONSTRAINT_NAME = 'PRIMARY', \
             REFERENCED_TABLE_NAME IS NOT NULL \
         FROM information_schema.KEY_COLUMN_USAGE WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?",
    )
    .bind(&table.schema)
    .bind(&table.name)
    .fetch_all(connection)
    .await
    .map_err(map_sqlx_error)?;
    let mut marks = KeyMarks {
        primary: HashSet::new(),
        foreign: HashSet::new(),
    };
    for (column, primary, foreign) in rows {
        if primary {
            marks.primary.insert(column.clone());
        }
        if foreign {
            marks.foreign.insert(column);
        }
    }
    Ok(marks)
}

/// Position, name, type, base type, nullable, default, extra, generation expression,
/// collation and comment.
type ColumnRecord = (
    u64,
    String,
    String,
    String,
    bool,
    Option<String>,
    String,
    String,
    Option<String>,
    String,
);

fn column_detail(record: ColumnRecord, relation: &Relation, marks: &KeyMarks) -> ColumnDetail {
    let (
        position,
        name,
        type_name,
        data_type,
        nullable,
        default,
        extra,
        generation,
        collation,
        comment,
    ) = record;
    ColumnDetail {
        position: u32::try_from(position).unwrap_or(u32::MAX),
        primary_key: marks.primary.contains(&name),
        foreign_key: marks.foreign.contains(&name),
        default: default.map(|default| default_expression(&default, &data_type, &extra)),
        extras: extras(&extra, &generation),
        collation: collation.filter(|collation| Some(collation) != relation.collation.as_ref()),
        comment: non_empty(comment),
        name,
        type_name,
        nullable,
    }
}

/// The catalog gives a literal default without its quotes, and an expression escaped.
fn default_expression(default: &str, data_type: &str, extra: &str) -> String {
    if extra.to_ascii_uppercase().contains("DEFAULT_GENERATED") {
        return unescape_expression(default);
    }
    let is_text = matches!(
        data_type,
        "char" | "varchar" | "tinytext" | "text" | "mediumtext" | "longtext" | "enum" | "set"
    );
    let is_moment = matches!(data_type, "date" | "datetime" | "timestamp" | "time");
    if is_text || is_moment {
        quote_literal(default)
    } else {
        default.to_owned()
    }
}

fn extras(extra: &str, generation: &str) -> Vec<ColumnExtra> {
    let upper = extra.to_ascii_uppercase();
    let mut extras = Vec::new();
    if upper.contains("AUTO_INCREMENT") {
        extras.push(ColumnExtra::AutoIncrement);
    }
    let stored = upper.contains("STORED GENERATED");
    if stored || upper.contains("VIRTUAL GENERATED") {
        extras.push(ColumnExtra::Generated {
            expression: non_empty(unescape_expression(generation)),
            stored,
        });
    }
    if let Some(start) = upper.find("ON UPDATE ") {
        let rest = &extra[start + "ON UPDATE ".len()..];
        let expression = rest.split_whitespace().next().unwrap_or_default();
        extras.push(ColumnExtra::OnUpdate {
            expression: expression.to_owned(),
        });
    }
    if upper.split_whitespace().any(|word| word == "INVISIBLE") {
        extras.push(ColumnExtra::Invisible);
    }
    extras
}
