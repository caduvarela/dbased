//! The DDL of a trigger, sequence or role on its own (docs/PROJECT.md 33.2).

use dbased_commands::{DdlNote, Details, TableName};
use sqlx::postgres::PgPool;
use sqlx::postgres::types::Oid;

use super::super::details::{column, find_relation, missing};
use super::super::errors::map_sqlx_error;
use super::super::quote_identifier;
use super::facts::LastValue;
use super::{begin, build, facts, gaps, lock, rebuilt};
use crate::CoreError;

const TRIGGER_SQL: &str = "\
    SELECT oid, quote_ident(tgname) AS name FROM pg_trigger \
    WHERE tgrelid = $1 AND tgname = $2 AND NOT tgisinternal";

const SEQUENCE_SQL: &str = "\
    SELECT c.oid FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
    WHERE n.nspname = $1 AND c.relname = $2 AND c.relkind = 'S'";

pub(in super::super) async fn trigger(
    pool: &PgPool,
    table: &TableName,
    name: &str,
) -> Result<Details, CoreError> {
    let relation = find_relation(pool, table).await?;
    let mut transaction = begin(pool).await?;
    lock(&mut transaction, &relation).await?;
    let found = sqlx::query(TRIGGER_SQL)
        .bind(relation.oid)
        .bind(name)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
    let object = format!(
        "{} on {}.{}",
        quote_identifier(name),
        quote_identifier(&table.schema),
        quote_identifier(&table.name)
    );
    let gone = || missing(format!("the trigger {object} does not exist"));
    let Some(row) = found else {
        return Err(gone());
    };
    let oid: Oid = column(&row, "oid")?;
    let quoted: String = column(&row, "name")?;
    let triggers = facts::objects::triggers(&mut transaction, relation.oid).await?;
    let Some(trigger) = triggers.into_iter().find(|trigger| trigger.name == quoted) else {
        return Err(gone());
    };
    let statements = build::trigger(&relation.qualified_name, trigger);
    let gaps = gaps::trigger(&mut transaction, oid).await?;
    transaction.commit().await.map_err(map_sqlx_error)?;
    Ok(rebuilt(&object, &statements, gaps, Vec::new()))
}

pub(in super::super) async fn sequence(
    pool: &PgPool,
    schema: &str,
    name: &str,
) -> Result<Details, CoreError> {
    let mut transaction = begin(pool).await?;
    let found: Option<Oid> = sqlx::query_scalar(SEQUENCE_SQL)
        .bind(schema)
        .bind(name)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(map_sqlx_error)?;
    let object = format!("{}.{}", quote_identifier(schema), quote_identifier(name));
    let Some(oid) = found else {
        return Err(missing(format!("the sequence {object} does not exist")));
    };
    let facts = facts::standalone::sequence(&mut transaction, oid).await?;
    let gaps = gaps::sequence(&mut transaction, oid).await?;
    let statements = build::sequence_alone(&facts);
    transaction.commit().await.map_err(map_sqlx_error)?;
    let notes = match facts.last_value {
        LastValue::Hidden => vec![DdlNote::LastValueHidden],
        _ => Vec::new(),
    };
    Ok(rebuilt(&object, &statements, gaps, notes))
}

pub(in super::super) async fn role(pool: &PgPool, name: &str) -> Result<Details, CoreError> {
    let mut transaction = begin(pool).await?;
    let found = facts::standalone::role(&mut transaction, name).await?;
    let object = quote_identifier(name);
    let Some(role) = found else {
        return Err(missing(format!("the role {object} does not exist")));
    };
    let gaps = gaps::server(&mut transaction).await?;
    transaction.commit().await.map_err(map_sqlx_error)?;
    let mut notes = vec![DdlNote::PasswordNotShown];
    if role.settings > 0 {
        notes.push(DdlNote::RoleSettings(role.settings));
    }
    Ok(rebuilt(&object, &build::role(&role), gaps, notes))
}
