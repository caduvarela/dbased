//! The triggers, sequences and roles of the tree (docs/PROJECT.md 33.2): one query each, with
//! no source text. The catalog is readable by everyone, so nothing is ever hidden.

use dbased_commands::{MetadataItem, MetadataItemKind, MetadataNode};
use sqlx::postgres::PgPool;

use super::errors::map_sqlx_error;
use crate::{CoreError, ObjectList};

// @NOTE: a clone on a partition has a parent; the trigger of the partitioned table stands for it.
const TRIGGERS_SQL: &str = "\
    SELECT t.tgname::text, c.relname::text \
    FROM pg_trigger t \
    JOIN pg_class c ON c.oid = t.tgrelid \
    JOIN pg_namespace n ON n.oid = c.relnamespace \
    WHERE n.nspname = $1 AND NOT t.tgisinternal AND t.tgparentid = 0 \
    LIMIT $2";

// @NOTE: `a` is the dependency of `OWNED BY` and `serial`, `i` that of an identity.
const SEQUENCES_SQL: &str = "\
    SELECT c.relname::text, t.relname::text || '.' || a.attname::text \
    FROM pg_class c \
    JOIN pg_namespace n ON n.oid = c.relnamespace \
    LEFT JOIN pg_depend d ON d.classid = 'pg_class'::regclass AND d.objid = c.oid \
        AND d.refclassid = 'pg_class'::regclass AND d.refobjsubid > 0 \
        AND d.deptype IN ('a', 'i') \
    LEFT JOIN pg_class t ON t.oid = d.refobjid \
    LEFT JOIN pg_attribute a ON a.attrelid = d.refobjid AND a.attnum = d.refobjsubid \
    WHERE n.nspname = $1 AND c.relkind = 'S' \
    LIMIT $2";

// @NOTE: the predefined `pg_` roles are the server's own, like the `pg_` schemas.
const ROLES_SQL: &str = "\
    SELECT rolname::text, rolcanlogin FROM pg_roles WHERE rolname NOT LIKE 'pg\\_%' LIMIT $1";

pub(super) async fn list(
    pool: &PgPool,
    node: &MetadataNode,
    limit: usize,
) -> Result<ObjectList, CoreError> {
    let query_limit = i64::try_from(limit).unwrap_or(i64::MAX).saturating_add(1);
    let items = match node {
        MetadataNode::Triggers { schema } => triggers(pool, schema, query_limit).await?,
        MetadataNode::Sequences { schema } => sequences(pool, schema, query_limit).await?,
        MetadataNode::Roles => roles(pool, query_limit).await?,
        _ => Vec::new(),
    };
    Ok(ObjectList::new(items, limit, Vec::new()))
}

async fn triggers(
    pool: &PgPool,
    schema: &str,
    query_limit: i64,
) -> Result<Vec<MetadataItem>, CoreError> {
    let rows = sqlx::query_as::<_, (String, String)>(TRIGGERS_SQL)
        .bind(schema)
        .bind(query_limit)
        .fetch_all(pool)
        .await
        .map_err(map_sqlx_error)?;
    let items = rows.into_iter().map(|(name, table)| MetadataItem {
        kind: MetadataItemKind::Trigger { table },
        name,
    });
    Ok(items.collect())
}

async fn sequences(
    pool: &PgPool,
    schema: &str,
    query_limit: i64,
) -> Result<Vec<MetadataItem>, CoreError> {
    let rows = sqlx::query_as::<_, (String, Option<String>)>(SEQUENCES_SQL)
        .bind(schema)
        .bind(query_limit)
        .fetch_all(pool)
        .await
        .map_err(map_sqlx_error)?;
    let items = rows.into_iter().map(|(name, owned_by)| MetadataItem {
        kind: MetadataItemKind::Sequence { owned_by },
        name,
    });
    Ok(items.collect())
}

async fn roles(pool: &PgPool, query_limit: i64) -> Result<Vec<MetadataItem>, CoreError> {
    let rows = sqlx::query_as::<_, (String, bool)>(ROLES_SQL)
        .bind(query_limit)
        .fetch_all(pool)
        .await
        .map_err(map_sqlx_error)?;
    let items = rows.into_iter().map(|(name, can_log_in)| MetadataItem {
        kind: MetadataItemKind::Role {
            host: None,
            can_log_in,
        },
        name,
    });
    Ok(items.collect())
}
