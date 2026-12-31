//! The triggers, events and accounts of the tree (docs/PROJECT.md 33.2): one query each, with
//! no source text. MySQL leaves out what a user may not see without saying so, so the grants are
//! read to tell it.

use dbased_commands::{ListLimit, MetadataItem, MetadataItemKind, MetadataNode};
use sqlx::MySqlConnection;
use sqlx::mysql::MySqlPool;

use super::details_grants::{allow_in_schema, allow_on_table};
use super::details_triggers::grants;
use super::errors::map_sqlx_error;
use crate::{CoreError, ObjectList, TableRef};

/// The SQLSTATE of a refused table or column.
const ACCESS_DENIED: &str = "42000";

const TRIGGERS_SQL: &str = "\
    SELECT CAST(TRIGGER_NAME AS CHAR), CAST(EVENT_OBJECT_TABLE AS CHAR) \
    FROM information_schema.TRIGGERS WHERE TRIGGER_SCHEMA = ? LIMIT ?";

const EVENTS_SQL: &str = "\
    SELECT CAST(EVENT_NAME AS CHAR) \
    FROM information_schema.EVENTS WHERE EVENT_SCHEMA = ? LIMIT ?";

// @NOTE: only these columns, never the ones that hold passwords. A role is a locked account.
// The accounts MySQL makes for itself are left out.
const ACCOUNTS_SQL: &str = "\
    SELECT CAST(User AS CHAR), CAST(Host AS CHAR), account_locked = 'N' \
    FROM mysql.user \
    WHERE NOT (Host = 'localhost' \
        AND User IN ('mysql.sys', 'mysql.session', 'mysql.infoschema')) \
    LIMIT ?";

// @NOTE: it cannot tell a role from a user, and shows others only to who may manage them.
const VISIBLE_ACCOUNTS_SQL: &str = "\
    SELECT CAST(USER AS CHAR), CAST(HOST AS CHAR), TRUE \
    FROM information_schema.USER_ATTRIBUTES \
    WHERE NOT (HOST = 'localhost' \
        AND USER IN ('mysql.sys', 'mysql.session', 'mysql.infoschema')) \
    LIMIT ?";

pub(super) async fn list(
    pool: &MySqlPool,
    node: &MetadataNode,
    limit: usize,
) -> Result<ObjectList, CoreError> {
    let query_limit = i64::try_from(limit).unwrap_or(i64::MAX).saturating_add(1);
    let mut connection = pool.acquire().await.map_err(map_sqlx_error)?;
    let (items, limits) = match node {
        MetadataNode::Triggers { schema } => triggers(&mut connection, schema, query_limit).await?,
        MetadataNode::Events { schema } => events(&mut connection, schema, query_limit).await?,
        MetadataNode::Roles => accounts(&mut connection, query_limit).await?,
        _ => (Vec::new(), Vec::new()),
    };
    Ok(ObjectList::new(items, limit, limits))
}

type Listed = (Vec<MetadataItem>, Vec<ListLimit>);

async fn triggers(
    connection: &mut MySqlConnection,
    schema: &str,
    query_limit: i64,
) -> Result<Listed, CoreError> {
    let rows = sqlx::query_as::<_, (String, String)>(TRIGGERS_SQL)
        .bind(schema)
        .bind(query_limit)
        .fetch_all(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let items = rows.into_iter().map(|(name, table)| MetadataItem {
        kind: MetadataItemKind::Trigger { table },
        name,
    });
    let items = items.collect();
    // @NOTE: a right on some tables only lists theirs, which is not the whole list either.
    let limits = if allow_in_schema(&grants(connection).await?, "TRIGGER", schema) {
        Vec::new()
    } else {
        vec![ListLimit::TriggersHidden]
    };
    Ok((items, limits))
}

async fn events(
    connection: &mut MySqlConnection,
    schema: &str,
    query_limit: i64,
) -> Result<Listed, CoreError> {
    let rows = sqlx::query_scalar::<_, String>(EVENTS_SQL)
        .bind(schema)
        .bind(query_limit)
        .fetch_all(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let items = rows.into_iter().map(|name| MetadataItem {
        kind: MetadataItemKind::Event,
        name,
    });
    let items = items.collect();
    let limits = if allow_in_schema(&grants(connection).await?, "EVENT", schema) {
        Vec::new()
    } else {
        vec![ListLimit::OnlyVisibleEvents]
    };
    Ok((items, limits))
}

async fn accounts(connection: &mut MySqlConnection, query_limit: i64) -> Result<Listed, CoreError> {
    let grants = grants(connection).await?;
    let table = TableRef {
        schema: "mysql".to_owned(),
        name: "user".to_owned(),
    };
    if allow_on_table(&grants, "SELECT", &table) {
        match account_rows(connection, ACCOUNTS_SQL, query_limit).await {
            Ok(rows) => return Ok((rows, Vec::new())),
            // @NOTE: a grant on some columns reads as one on the table, and is refused.
            Err(CoreError::Database(error)) if error.sqlstate == ACCESS_DENIED => {}
            Err(error) => return Err(error),
        }
    }
    let items = account_rows(connection, VISIBLE_ACCOUNTS_SQL, query_limit).await?;
    // @NOTE: one account is the user's own.
    let limits = if items.len() <= 1 {
        vec![ListLimit::OnlyOwnUser]
    } else {
        Vec::new()
    };
    Ok((items, limits))
}

async fn account_rows(
    connection: &mut MySqlConnection,
    sql: &'static str,
    query_limit: i64,
) -> Result<Vec<MetadataItem>, CoreError> {
    let rows = sqlx::query_as::<_, (String, String, bool)>(sql)
        .bind(query_limit)
        .fetch_all(connection)
        .await
        .map_err(map_sqlx_error)?;
    let items = rows
        .into_iter()
        .map(|(name, host, can_log_in)| MetadataItem {
            kind: MetadataItemKind::Role {
                host: Some(host),
                can_log_in,
            },
            name,
        });
    Ok(items.collect())
}
