//! The batched column query over a real MySQL (docs/PROJECT.md 15.3).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::time::Duration;

use dbased_core::drivers::mysql::MysqlDriver;
use dbased_core::{Column, DriverFactory, TableRef};
use sqlx::Connection as _;
use support::mysql::TestDatabase;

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

#[tokio::test]
async fn one_query_answers_tables_of_several_databases() {
    let database = TestDatabase::create().await;
    let other = format!("{}_other", database.name);
    database
        .setup(&[
            "CREATE TABLE users (id INT PRIMARY KEY, email VARCHAR(40))",
            "CREATE VIEW emails AS SELECT email FROM users",
            &format!("CREATE DATABASE `{other}`"),
            &format!("CREATE TABLE `{other}`.`Invoice Lines` (`Total` DECIMAL(10,2) NOT NULL)"),
            &format!("CREATE TABLE `{other}`.`it's \"odd\"` (a INT)"),
        ])
        .await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();
    let users = table(&database.name, "users");
    let lines = table(&other, "Invoice Lines");
    let odd = table(&other, "it's \"odd\"");
    let system = table("information_schema", "TABLES");
    let asked = [
        users.clone(),
        lines.clone(),
        odd.clone(),
        system.clone(),
        table(&database.name, "emails"),
        table(&database.name, "missing"),
        table(&database.name, "Users"),
        table(&database.name, &"x".repeat(80)),
    ];

    let found = driver.columns_of(&asked).await.unwrap();

    assert_eq!(found.len(), 5, "{found:?}");
    assert_eq!(
        columns_of(&found, &users),
        [
            column("id", "int", false),
            column("email", "varchar(40)", true),
        ]
    );
    assert_eq!(
        columns_of(&found, &lines),
        [column("Total", "decimal(10,2)", false)]
    );
    assert_eq!(columns_of(&found, &odd).len(), 1);
    assert_eq!(columns_of(&found, &system)[0].name, "TABLE_CATALOG");
    assert!(driver.columns_of(&[]).await.unwrap().is_empty());

    let views = driver.list_views("information_schema").await.unwrap();
    assert!(views.iter().any(|view| view.name == "TABLES"), "{views:?}");
    driver.close().await;
}

#[tokio::test]
async fn an_alter_waiting_for_a_lock_does_not_block() {
    let database = TestDatabase::create().await;
    database
        .setup(&["CREATE TABLE users (id INT PRIMARY KEY)"])
        .await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();
    let mut reader = database.connection().await;
    sqlx::raw_sql("BEGIN; SELECT * FROM users")
        .execute(&mut reader)
        .await
        .unwrap();
    let mut writer = database.connection().await;
    let alter = tokio::spawn(async move {
        sqlx::raw_sql("ALTER TABLE users ADD COLUMN later INT")
            .execute(&mut writer)
            .await
            .map(|_| ())
    });
    // @NOTE: long enough for the statement to reach its lock wait.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let users = table(&database.name, "users");

    let load = driver.columns_of(std::slice::from_ref(&users));
    let found = tokio::time::timeout(Duration::from_secs(5), load)
        .await
        .expect("the load does not wait for the lock")
        .unwrap();

    assert!(!alter.is_finished());
    assert_eq!(columns_of(&found, &users).len(), 1);
    reader.close().await.unwrap();
    alter.await.unwrap().unwrap();
    driver.close().await;
}

#[tokio::test]
async fn the_names_carry_the_current_database() {
    let database = TestDatabase::create().await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();

    let names = driver.object_names(10).await.unwrap();

    assert_eq!(names.search_path, [database.name.as_str()]);
    driver.close().await;
}
