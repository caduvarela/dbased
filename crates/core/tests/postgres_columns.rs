//! The batched column query over a real Postgres (docs/PROJECT.md 15.3).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::time::Duration;

use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{Column, Driver, DriverFactory, Session, StatementStatus, TableRef};
use sqlx::Connection as _;
use support::{TestDatabase, run_with};
use tokio_util::sync::CancellationToken;

fn table(schema: &str, name: &str) -> TableRef {
    TableRef {
        schema: schema.to_owned(),
        name: name.to_owned(),
    }
}

fn column(name: &str, data_type: &str, nullable: bool) -> Column {
    Column {
        name: name.to_owned(),
        data_type: data_type.to_owned(),
        nullable,
    }
}

fn columns_of<'a>(found: &'a [(TableRef, Vec<Column>)], wanted: &TableRef) -> &'a [Column] {
    found
        .iter()
        .find(|(table, _)| table == wanted)
        .map(|(_, columns)| columns.as_slice())
        .unwrap_or_else(|| panic!("no {wanted:?} in {found:?}"))
}

async fn prepared() -> (TestDatabase, Box<dyn Driver>) {
    let database = TestDatabase::create().await;
    let mut connection = database.connection().await;
    let setup = "create schema sales; \
        create table users (id int primary key, email varchar(40), gone text); \
        alter table users drop column gone; \
        create table sales.\"Invoice Lines\" (\"Total\" numeric(10,2) not null); \
        create view emails as select email from users; \
        create materialized view cached as select id from users";
    sqlx::raw_sql(setup).execute(&mut connection).await.unwrap();
    connection.close().await.unwrap();
    let driver = PostgresDriver::connect(database.config()).await.unwrap();
    (database, driver)
}

#[tokio::test]
async fn one_query_answers_tables_of_several_schemas() {
    let (_database, driver) = prepared().await;
    let users = table("public", "users");
    let lines = table("sales", "Invoice Lines");
    let asked = [
        users.clone(),
        lines.clone(),
        table("public", "emails"),
        table("public", "cached"),
        table("public", "missing"),
        table("sales", "invoice lines"),
        table("public", "users_pkey"),
        table("information_schema", "tables"),
        table("pg_catalog", "pg_class"),
    ];

    let found = driver.columns_of(&asked).await.unwrap();

    assert_eq!(found.len(), 6, "{found:?}");
    assert_eq!(
        columns_of(&found, &users),
        [
            column("id", "integer", false),
            column("email", "character varying(40)", true),
        ]
    );
    assert_eq!(
        columns_of(&found, &lines),
        [column("Total", "numeric(10,2)", false)]
    );
    assert_eq!(columns_of(&found, &asked[2]).len(), 1);
    assert_eq!(columns_of(&found, &asked[3]).len(), 1);
    assert_eq!(columns_of(&found, &asked[7])[0].name, "table_catalog");
    assert_eq!(columns_of(&found, &asked[8])[0].name, "oid");
    assert!(driver.columns_of(&[]).await.unwrap().is_empty());
    driver.close().await;
}

#[tokio::test]
async fn an_open_alter_table_elsewhere_does_not_block() {
    let (database, driver) = prepared().await;
    let mut other = database.connection().await;
    sqlx::raw_sql("begin; alter table users add column later int")
        .execute(&mut other)
        .await
        .unwrap();
    let users = table("public", "users");

    let load = driver.columns_of(std::slice::from_ref(&users));
    let found = tokio::time::timeout(Duration::from_secs(5), load)
        .await
        .expect("the load does not wait for the lock")
        .unwrap();

    assert_eq!(columns_of(&found, &users).len(), 2);
    other.close().await.unwrap();
    driver.close().await;
}

/// Runs one statement that must succeed.
async fn run(session: &mut Box<dyn Session>, sql: &str) {
    let outcome = run_with(session, sql, CancellationToken::new()).await;
    assert_eq!(
        outcome.outcome.status,
        StatementStatus::Completed,
        "{sql}: {:?}",
        outcome.outcome.server_error
    );
}

async fn path(session: &mut Box<dyn Session>) -> Vec<String> {
    session.search_path().await.unwrap().unwrap()
}

#[tokio::test]
async fn a_session_reports_the_path_it_is_on() {
    let (_database, driver) = prepared().await;
    let mut session = driver.open_session().await.unwrap();

    assert_eq!(path(&mut session).await, ["postgres", "public"]);

    run(
        &mut session,
        "set search_path to Sales, \"Odd, name\", public",
    )
    .await;
    assert_eq!(path(&mut session).await, ["sales", "Odd, name", "public"]);

    run(&mut session, "begin").await;
    run(&mut session, "set local search_path to pg_catalog").await;
    assert_eq!(path(&mut session).await, ["pg_catalog"]);
    run(&mut session, "rollback").await;
    assert_eq!(path(&mut session).await, ["sales", "Odd, name", "public"]);

    run(&mut session, "create role reporter").await;
    run(&mut session, "set search_path to \"$user\"").await;
    run(&mut session, "set role reporter").await;
    assert_eq!(path(&mut session).await, ["reporter"]);
    session.close().await;
    driver.close().await;
}

#[tokio::test]
async fn the_names_carry_the_default_path() {
    let (_database, driver) = prepared().await;

    let names = driver.object_names(10).await.unwrap();

    assert_eq!(names.search_path, ["public"]);
    driver.close().await;
}
