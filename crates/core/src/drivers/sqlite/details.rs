//! The details of a table or view (docs/PROJECT.md Part 19): columns and DDL here, the other
//! sections next to it.

use dbased_commands::{
    ColumnDetail, ColumnExtra, Ddl, DdlOrigin, DetailObject, DetailSection, DetailUnavailable,
    Details, ObjectSummary, RelationKind, RowEstimate,
};
use dbased_sql::{Dialect, TokenKind, tokenize};
use sqlx::sqlite::SqlitePool;

use super::browse::{ColumnRecord, column_records, is_without_rowid, never_null, table_kind};
use super::errors::map_sqlx_error;
use super::{details_keys, details_triggers, objects};
use crate::browse::TableKind;
use crate::{CoreError, TableRef};

pub(super) async fn load(
    pool: &SqlitePool,
    object: &DetailObject,
    section: DetailSection,
) -> Result<Details, CoreError> {
    let not_applicable = Details::Unavailable(DetailUnavailable::NotApplicable);
    // @NOTE: SQLite has no stored routines, sequences, events or roles.
    let name = match object {
        DetailObject::Relation(name) => name,
        DetailObject::Trigger { table, name } if section == DetailSection::Ddl => {
            return objects::trigger(pool, table, name).await;
        }
        _ => return Ok(not_applicable),
    };
    let table = TableRef {
        schema: name.schema.clone(),
        name: name.name.clone(),
    };
    let kind = table_kind(pool, &table).await?;
    let is_view = kind == TableKind::View;
    match section {
        DetailSection::Columns => columns(pool, &table, kind).await,
        DetailSection::Indexes | DetailSection::Keys if is_view => Ok(not_applicable),
        DetailSection::Indexes => details_keys::indexes(pool, &table).await,
        DetailSection::Keys => details_keys::keys(pool, &table).await,
        DetailSection::Triggers => details_triggers::triggers(pool, &table).await,
        DetailSection::Ddl => ddl(pool, &table).await,
    }
}

async fn columns(
    pool: &SqlitePool,
    table: &TableRef,
    kind: TableKind,
) -> Result<Details, CoreError> {
    let records = column_records(pool, table).await?;
    let is_table = kind == TableKind::Table;
    let rowid_table = is_table && !is_without_rowid(pool, table).await?;
    let foreign =
        sqlx::query_scalar::<_, String>("SELECT \"from\" FROM pragma_foreign_key_list(?, ?)")
            .bind(&table.name)
            .bind(&table.schema)
            .fetch_all(pool)
            .await
            .map_err(map_sqlx_error)?;
    let visible = records.iter().filter(|record| record.hidden != 1);
    let columns = (1..)
        .zip(visible)
        .map(|(position, record)| ColumnDetail {
            position,
            name: record.name.clone(),
            type_name: record.declared_type.clone(),
            nullable: !never_null(&records, record, rowid_table, is_table),
            default: record.default.clone(),
            primary_key: record.primary_position > 0,
            foreign_key: foreign
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&record.name)),
            extras: extras(record),
            collation: None,
            comment: None,
        })
        .collect();
    Ok(Details::Columns {
        summary: summary(kind),
        columns,
    })
}

fn extras(record: &ColumnRecord) -> Vec<ColumnExtra> {
    // @NOTE: `table_xinfo` marks virtual generated columns with 2 and stored ones with 3.
    match record.hidden {
        2 | 3 => vec![ColumnExtra::Generated {
            expression: None,
            stored: record.hidden == 3,
        }],
        _ => Vec::new(),
    }
}

/// Size and row count would read the whole table, so neither is asked (19.2).
fn summary(kind: TableKind) -> ObjectSummary {
    let kind = match kind {
        TableKind::View => RelationKind::View,
        TableKind::VirtualTable => RelationKind::Virtual,
        _ => RelationKind::Table,
    };
    ObjectSummary {
        kind,
        comment: None,
        owner: None,
        engine: None,
        partitions: 0,
        size: None,
        rows: RowEstimate::Unknown,
    }
}

/// The stored text of the object, then of its indexes and triggers.
async fn ddl(pool: &SqlitePool, table: &TableRef) -> Result<Details, CoreError> {
    // @NOTE: automatic indexes have no text; the table's own text creates them.
    let statements = sqlx::query_scalar::<_, String>(
        "SELECT sql FROM main.sqlite_schema \
         WHERE tbl_name = ? COLLATE NOCASE AND sql IS NOT NULL \
         ORDER BY CASE type WHEN 'table' THEN 0 WHEN 'view' THEN 0 WHEN 'index' THEN 1 \
         ELSE 2 END, rowid",
    )
    .bind(&table.name)
    .fetch_all(pool)
    .await
    .map_err(map_sqlx_error)?;
    let terminated: Vec<String> = statements.iter().map(|sql| terminated(sql)).collect();
    let mut sql = terminated.join("\n\n");
    sql.push('\n');
    Ok(Details::Ddl(Ddl {
        sql,
        origin: DdlOrigin::AsTyped,
        gaps: Vec::new(),
        notes: Vec::new(),
    }))
}

/// Adds the `;` where a comment at the end of the stored text cannot swallow it.
pub(super) fn terminated(sql: &str) -> String {
    let tokens = tokenize(sql, Dialect::Sqlite);
    let last = tokens
        .iter()
        .rev()
        .find(|token| token.kind != TokenKind::Whitespace);
    match last.map(|token| (token.kind, token.text(sql))) {
        Some((TokenKind::LineComment, _)) => format!("{sql}\n;"),
        // @NOTE: SQLite accepts a block comment that is never closed.
        Some((TokenKind::BlockComment, text)) if !text.ends_with("*/") => format!("{sql}*/;"),
        _ => format!("{sql};"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminator_is_never_inside_a_comment() {
        assert_eq!(terminated("select 1"), "select 1;");
        assert_eq!(terminated("select 1 -- one"), "select 1 -- one\n;");
        assert_eq!(terminated("select 1 -- one\r\n"), "select 1 -- one\r\n\n;");
        assert_eq!(terminated("select 1 /* one */"), "select 1 /* one */;");
        assert_eq!(terminated("select 1 /* one"), "select 1 /* one*/;");
        assert_eq!(terminated("select '--'"), "select '--';");
    }
}
