//! The Postgres name index over a real server (docs/PROJECT.md 14.3).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::ObjectKind::{Function, Procedure, Table, View};
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{Driver, DriverFactory};
use sqlx::Connection as _;
use support::TestDatabase;
use support::names::{objects_of, schema_names, total};

async fn database_with(script: &'static str) -> (TestDatabase, Box<dyn Driver>) {
    let database = TestDatabase::create().await;
    let mut owner = database.connection().await;
    sqlx::raw_sql(script).execute(&mut owner).await.unwrap();
    owner.close().await.unwrap();
    let driver = PostgresDriver::connect(database.config()).await.unwrap();
    (database, driver)
}

const CATALOG: &str = "
    CREATE SCHEMA sales;
    CREATE SCHEMA vacant;
    CREATE EXTENSION pgcrypto;
    CREATE TABLE users (id bigint PRIMARY KEY);
    CREATE VIEW everyone AS SELECT id FROM users;
    CREATE MATERIALIZED VIEW frozen AS SELECT id FROM users;
    CREATE TABLE events (day date) PARTITION BY RANGE (day);
    CREATE TABLE sales.invoices (id bigint);
    CREATE FUNCTION sales.total(a int) RETURNS int LANGUAGE sql AS 'SELECT a';
    CREATE FUNCTION sales.total(a int, b int) RETURNS int LANGUAGE sql AS 'SELECT a + b';
    CREATE PROCEDURE sales.archive() LANGUAGE sql AS 'SELECT 1';
";

#[tokio::test]
async fn names_every_user_object_once() {
    let (_database, driver) = database_with(CATALOG).await;

    let names = driver.object_names(1000).await.unwrap();

    assert_eq!(schema_names(&names), ["public", "sales", "vacant"]);
    assert_eq!(
        objects_of(&names, "public"),
        [
            ("events", Table),
            ("everyone", View),
            ("frozen", View),
            ("users", Table),
        ]
    );
    assert_eq!(
        objects_of(&names, "sales"),
        [
            ("archive", Procedure),
            ("invoices", Table),
            ("total", Function),
        ]
    );
    assert!(objects_of(&names, "vacant").is_empty());
    assert!(!names.truncated);
    assert_eq!(names.routines_error, None);
    driver.close().await;
}

#[tokio::test]
async fn the_cap_covers_relations_and_routines_together() {
    let (_database, driver) = database_with(CATALOG).await;

    let relations_cut = driver.object_names(2).await.unwrap();
    let routines_cut = driver.object_names(6).await.unwrap();
    let exact = driver.object_names(7).await.unwrap();

    assert_eq!(total(&relations_cut), 2);
    assert!(relations_cut.truncated);
    assert_eq!(total(&routines_cut), 6);
    assert!(routines_cut.truncated);
    assert_eq!(total(&exact), 7);
    assert!(!exact.truncated);
    driver.close().await;
}
