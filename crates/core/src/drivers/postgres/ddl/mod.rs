//! DDL rebuilt from the catalog (docs/PROJECT.md 19.4): read the facts, then build the text.

mod build;
mod facts;
mod gaps;
mod standalone;

use dbased_commands::{Ddl, DdlGap, DdlNote, DdlOrigin, DetailUnavailable, Details, TableName};
use sqlx::postgres::PgPool;
use sqlx::postgres::types::Oid;
use sqlx::{PgConnection, Postgres, QueryBuilder, Transaction};

use super::details::{LOCK_TIMEOUT, Relation, column, find_relation, letter, missing};
use super::errors::map_sqlx_error;
use super::quote_identifier;
use crate::CoreError;

pub(super) use standalone::{role, sequence, trigger};

// @NOTE: one snapshot for all the queries.
const BEGIN: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY";
// @NOTE: so that every name comes out with its schema.
const NO_SEARCH_PATH: &str = "SET LOCAL search_path = ''";

/// A definition the server did not give means the object changed under the read.
fn defined<T>(value: Option<T>) -> Result<T, CoreError> {
    value.ok_or_else(|| CoreError::Protocol("the object changed while it was read".to_owned()))
}

async fn begin(pool: &PgPool) -> Result<Transaction<'static, Postgres>, CoreError> {
    let mut transaction = pool.begin_with(BEGIN).await.map_err(map_sqlx_error)?;
    for setting in [NO_SEARCH_PATH, LOCK_TIMEOUT] {
        sqlx::query(setting)
            .execute(&mut *transaction)
            .await
            .map_err(map_sqlx_error)?;
    }
    Ok(transaction)
}

pub(super) async fn relation(pool: &PgPool, table: &TableName) -> Result<Details, CoreError> {
    let found = find_relation(pool, table).await?;
    let mut transaction = begin(pool).await?;
    lock(&mut transaction, &found).await?;
    let (statements, notes) = if found.is_view() {
        let statements = view_statements(&mut transaction, &found).await?;
        (statements, Vec::new())
    } else {
        let statements = table_statements(&mut transaction, &found).await?;
        (statements, separate_tables(&mut transaction, &found).await?)
    };
    let gaps = gaps::relation(&mut transaction, found.oid).await?;
    transaction.commit().await.map_err(map_sqlx_error)?;
    let object = format!(
        "{}.{}",
        quote_identifier(&table.schema),
        quote_identifier(&table.name)
    );
    Ok(rebuilt(&object, &statements, gaps, notes))
}

/// The lock of any `SELECT`: an `ALTER TABLE` waits while the server prints the definitions.
// @NOTE: some `pg_get_*` functions read the current catalog, not the snapshot.
async fn lock(connection: &mut PgConnection, relation: &Relation) -> Result<(), CoreError> {
    if relation.is_view() || !relation.lockable {
        return Ok(());
    }
    let mut statement = QueryBuilder::<Postgres>::new("LOCK TABLE ONLY ");
    // @NOTE: quoted by the server.
    statement.push(&relation.qualified_name);
    statement.push(" IN ACCESS SHARE MODE");
    statement
        .build()
        .execute(connection)
        .await
        .map_err(map_sqlx_error)?;
    Ok(())
}

async fn table_statements(
    connection: &mut PgConnection,
    relation: &Relation,
) -> Result<Vec<String>, CoreError> {
    let oid = relation.oid;
    let mut table = facts::relation::table(connection, oid).await?;
    table.indexes = facts::objects::indexes(connection, oid).await?;
    table.statistics = facts::objects::statistics(connection, oid).await?;
    table.rules = facts::objects::rules(connection, oid).await?;
    table.triggers = facts::objects::triggers(connection, oid).await?;
    table.policies = facts::objects::policies(connection, oid).await?;
    let identities = table
        .columns
        .iter()
        .filter_map(|column| column.identity.as_ref().map(|identity| &identity.sequence));
    let sequences: Vec<_> = table.sequences.iter().chain(identities).collect();
    table.access =
        facts::access::relation(connection, oid, "TABLE", &table.name, &sequences).await?;
    Ok(build::table(&table))
}

async fn view_statements(
    connection: &mut PgConnection,
    relation: &Relation,
) -> Result<Vec<String>, CoreError> {
    let oid = relation.oid;
    let materialized = relation.kind == 'm';
    let mut view = facts::relation::view(connection, oid, materialized).await?;
    view.indexes = facts::objects::indexes(connection, oid).await?;
    view.statistics = facts::objects::statistics(connection, oid).await?;
    view.rules = facts::objects::rules(connection, oid).await?;
    view.triggers = facts::objects::triggers(connection, oid).await?;
    let kind = if materialized {
        "MATERIALIZED VIEW"
    } else {
        "VIEW"
    };
    view.access = facts::access::relation(connection, oid, kind, &view.name, &[]).await?;
    Ok(build::view(&view))
}

/// Its partitions or children are tables with DDL of their own.
async fn separate_tables(
    connection: &mut PgConnection,
    relation: &Relation,
) -> Result<Vec<DdlNote>, CoreError> {
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_inherits WHERE inhparent = $1")
        .bind(relation.oid)
        .fetch_one(connection)
        .await
        .map_err(map_sqlx_error)?;
    let count = u64::try_from(count).unwrap_or(0);
    Ok(match (count, relation.kind) {
        (0, _) => Vec::new(),
        (_, 'p') => vec![DdlNote::SeparatePartitions(count)],
        _ => vec![DdlNote::SeparateChildren(count)],
    })
}

fn rebuilt(object: &str, statements: &[String], gaps: Vec<DdlGap>, notes: Vec<DdlNote>) -> Details {
    Details::Ddl(Ddl {
        sql: build::script(object, &gaps, statements),
        origin: DdlOrigin::Rebuilt,
        gaps,
        notes,
    })
}

// @NOTE: under the connection's own `search_path`, the one the explorer's text was made with.
const ROUTINE_SQL: &str = "\
    SELECT p.oid, p.prokind::text AS kind \
    FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace \
    WHERE n.nspname = $1 AND p.proname = $2 \
        AND pg_get_function_identity_arguments(p.oid) = $3 AND (p.prokind = 'p') = $4";

pub(super) async fn routine(
    pool: &PgPool,
    schema: &str,
    name: &str,
    arguments: &str,
    procedure: bool,
) -> Result<Details, CoreError> {
    let found = sqlx::query(ROUTINE_SQL)
        .bind(schema)
        .bind(name)
        .bind(arguments)
        .bind(procedure)
        .fetch_optional(pool)
        .await
        .map_err(map_sqlx_error)?;
    let object = format!(
        "{}.{}({arguments})",
        quote_identifier(schema),
        quote_identifier(name)
    );
    let Some(row) = found else {
        return Err(missing(format!("the routine {object} does not exist")));
    };
    if letter(&row, "kind")? == 'a' {
        return Ok(Details::Unavailable(DetailUnavailable::Aggregate));
    }
    let oid: Oid = column(&row, "oid")?;
    let mut transaction = begin(pool).await?;
    let facts = facts::routine::routine(&mut transaction, oid, procedure).await?;
    let gaps = gaps::routine(&mut transaction, oid).await?;
    transaction.commit().await.map_err(map_sqlx_error)?;
    Ok(rebuilt(&object, &build::routine(&facts), gaps, Vec::new()))
}
