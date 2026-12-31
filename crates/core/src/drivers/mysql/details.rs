//! Table details and DDL (docs/PROJECT.md Part 19), answered on one pooled connection.

use dbased_commands::{DetailObject, DetailSection, DetailUnavailable, Details, TableName};
use sqlx::MySqlConnection;
use sqlx::mysql::MySqlPool;

use super::errors::map_sqlx_error;
use super::{details_columns, details_ddl, details_keys, details_objects, details_triggers};
use crate::{CoreError, TableRef};

pub(super) async fn load(
    pool: &MySqlPool,
    object: &DetailObject,
    section: DetailSection,
) -> Result<Details, CoreError> {
    let mut connection = pool.acquire().await.map_err(map_sqlx_error)?;
    // @NOTE: the server waits a year by default for a table another session is altering.
    sqlx::raw_sql("SET SESSION lock_wait_timeout = 2")
        .execute(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let answer = answer(&mut connection, object, section).await;
    // @NOTE: restored also after a failure. A connection that cannot be restored is not
    // given back to the pool.
    let restored = sqlx::raw_sql("SET SESSION lock_wait_timeout = DEFAULT")
        .execute(&mut *connection)
        .await;
    if restored.is_err() {
        connection.close_on_drop();
    }
    answer
}

async fn answer(
    connection: &mut MySqlConnection,
    object: &DetailObject,
    section: DetailSection,
) -> Result<Details, CoreError> {
    match object {
        DetailObject::Relation(name) => relation(connection, name, section).await,
        DetailObject::Routine {
            schema,
            name,
            procedure,
            ..
        } => match section {
            DetailSection::Ddl => details_ddl::routine(connection, schema, name, *procedure).await,
            _ => Ok(Details::Unavailable(DetailUnavailable::NotApplicable)),
        },
        DetailObject::Trigger { table, name } if section == DetailSection::Ddl => {
            details_objects::trigger(connection, &table.schema, name).await
        }
        DetailObject::Event { schema, name } if section == DetailSection::Ddl => {
            details_objects::event(connection, schema, name).await
        }
        DetailObject::Role { name, host } if section == DetailSection::Ddl => {
            details_objects::account(connection, name, host.as_deref()).await
        }
        // @NOTE: MySQL has no sequences.
        DetailObject::Trigger { .. }
        | DetailObject::Sequence { .. }
        | DetailObject::Event { .. }
        | DetailObject::Role { .. } => Ok(Details::Unavailable(DetailUnavailable::NotApplicable)),
    }
}

async fn relation(
    connection: &mut MySqlConnection,
    name: &TableName,
    section: DetailSection,
) -> Result<Details, CoreError> {
    let table = TableRef {
        schema: name.schema.clone(),
        name: name.name.clone(),
    };
    let relation = details_columns::find_relation(connection, &table).await?;
    match section {
        DetailSection::Columns => details_columns::columns(connection, &table, &relation).await,
        DetailSection::Indexes | DetailSection::Keys if relation.is_view => {
            Ok(Details::Unavailable(DetailUnavailable::NotApplicable))
        }
        DetailSection::Indexes => details_keys::indexes(connection, &table).await,
        DetailSection::Keys => details_keys::keys(connection, &table).await,
        DetailSection::Triggers => details_triggers::triggers(connection, &table).await,
        DetailSection::Ddl => details_ddl::relation(connection, &table, relation.is_view).await,
    }
}
