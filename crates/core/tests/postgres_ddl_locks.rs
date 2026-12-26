//! The lock the DDL read takes, and a detach that was interrupted (docs/PROJECT.md 19.4, 19.5).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::time::Duration;

use dbased_commands::{Ddl, DdlGap, DetailObject, DetailSection, Details, TableName};
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{Driver, DriverFactory};
use sqlx::{AssertSqlSafe, Connection as _, PgConnection};
use support::TestDatabase;
use support::details_corpus::run_script;

const SETUP: &str = "\
    CREATE TABLE parent (id integer, twice integer GENERATED ALWAYS AS (id * 2) STORED); \
    CREATE TABLE child () INHERITS (parent); \
    CREATE TABLE measures (year integer) PARTITION BY LIST (year); \
    CREATE TABLE measures_1 PARTITION OF measures FOR VALUES IN (1);";

async fn prepared() -> (TestDatabase, Box<dyn Driver>) {
    let database = TestDatabase::create().await;
    let mut connection = database.connection().await;
    run_script(&mut connection, SETUP).await;
    connection.close().await.unwrap();
    let driver = PostgresDriver::connect(database.config()).await.unwrap();
    (database, driver)
}

async fn ddl(driver: &dyn Driver, name: &str) -> Ddl {
    let object = DetailObject::Relation(TableName {
        schema: "public".to_owned(),
        name: name.to_owned(),
    });
    match driver.details(&object, DetailSection::Ddl).await {
        Ok(Details::Ddl(ddl)) => ddl,
        other => panic!("ddl of {name}: {other:?}"),
    }
}

async fn attempt(connection: &mut PgConnection, sql: &'static str) -> Option<String> {
    let result = sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
        .execute(connection)
        .await;
    let error = result.err()?;
    let database = error.as_database_error().expect("a server error");
    Some(database.code().unwrap_or_default().into_owned())
}

/// Waits until some backend waits for a lock on `table`.
async fn someone_waits_on(connection: &mut PgConnection, table: &str) {
    loop {
        let waiting: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_locks l JOIN pg_class c ON c.oid = l.relation \
             WHERE c.relname = $1 AND NOT l.granted \
                 AND l.database = (SELECT oid FROM pg_database WHERE datname = current_database()))",
        )
        .bind(table)
        .fetch_one(&mut *connection)
        .await
        .unwrap();
        if waiting {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn an_alter_table_waits_for_the_read_and_works_after_it() {
    let (database, driver) = prepared().await;
    let mut holder = database.connection().await;
    let mut watcher = database.connection().await;
    let mut alterer = database.connection().await;
    // @NOTE: the read of the child stops at the expression of its parent, holding the child.
    run_script(
        &mut holder,
        "BEGIN; LOCK TABLE ONLY parent IN ACCESS EXCLUSIVE MODE",
    )
    .await;
    let alter = "SET lock_timeout = '100ms'; ALTER TABLE child ADD COLUMN later integer";

    let read = ddl(driver.as_ref(), "child");
    let meanwhile = async {
        let waiting = someone_waits_on(&mut watcher, "parent");
        tokio::time::timeout(Duration::from_secs(30), waiting)
            .await
            .expect("the read waits for the parent");
        let refused = attempt(&mut alterer, alter).await;
        run_script(&mut holder, "COMMIT").await;
        refused
    };
    let (read, refused) = tokio::join!(read, meanwhile);

    assert_eq!(refused.as_deref(), Some("55P03"));
    assert!(
        read.sql.contains("INHERITS (public.parent)"),
        "{}",
        read.sql
    );
    assert!(!read.sql.contains("later"));
    assert_eq!(attempt(&mut alterer, alter).await, None);
    driver.close().await;
}

#[tokio::test]
async fn an_interrupted_detach_is_a_gap() {
    let (database, driver) = prepared().await;
    let mut reader = database.connection().await;
    let mut detacher = database.connection().await;
    run_script(&mut reader, "BEGIN; SELECT * FROM measures").await;
    run_script(&mut detacher, "SET statement_timeout = '2s'").await;
    let detach = "ALTER TABLE measures DETACH PARTITION measures_1 CONCURRENTLY";
    assert_eq!(
        attempt(&mut detacher, detach).await.as_deref(),
        Some("57014")
    );
    run_script(&mut reader, "COMMIT").await;

    let found = ddl(driver.as_ref(), "measures_1").await;

    let parent = "public.measures".to_owned();
    assert_eq!(found.gaps, [DdlGap::DetachPending { parent }]);
    assert!(found.sql.starts_with("-- INCOMPLETE"), "{}", found.sql);
    reader.close().await.unwrap();
    detacher.close().await.unwrap();
    driver.close().await;
}
