//! The batched column load over a SQLite file (docs/PROJECT.md 15.3).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_core::{Column, Driver, TableRef};
use support::sqlite::{Database, succeed};

fn table(schema: &str, name: &str) -> TableRef {
    TableRef {
        schema: schema.to_owned(),
        name: name.to_owned(),
    }
}

/// `schema.table(column type?, ...)`, a `?` marking a nullable column.
async fn described(driver: &dyn Driver, tables: &[TableRef]) -> Vec<String> {
    let found = driver.columns_of(tables).await.unwrap();
    found
        .iter()
        .map(|(table, columns)| {
            let columns: Vec<String> = columns.iter().map(column).collect();
            format!("{}.{}({})", table.schema, table.name, columns.join(", "))
        })
        .collect()
}

fn column(column: &Column) -> String {
    let nullable = if column.nullable { "?" } else { "" };
    format!("{} {}{nullable}", column.name, column.data_type)
}

#[tokio::test]
async fn answers_the_tables_and_views_that_exist_in_the_order_asked() {
    let database = Database::create().await;
    let driver = database.driver().await;
    let mut session = driver.open_session().await.unwrap();
    for statement in [
        "create table users (id integer not null, email text)",
        "create view emails as select email from users",
        "create virtual table notes using fts5(body)",
        "create table gone (a int)",
        "create view broken as select a from gone",
        "drop table gone",
    ] {
        succeed(&mut session, statement).await;
    }
    session.close().await;

    let found = described(
        driver.as_ref(),
        &[
            table("main", "emails"),
            table("main", "missing"),
            table("main", "broken"),
            table("nowhere", "users"),
            table("main", "USERS"),
            table("main", "notes"),
        ],
    )
    .await;

    assert_eq!(
        found,
        [
            "main.emails(email TEXT?)",
            "main.USERS(id INTEGER, email TEXT?)",
            "main.notes(body ?)",
        ]
    );
    assert!(described(driver.as_ref(), &[]).await.is_empty());
    driver.close().await;
}

#[tokio::test]
async fn the_names_carry_main_as_the_path() {
    let database = Database::create().await;
    let driver = database.driver().await;

    let names = driver.object_names(10).await.unwrap();

    assert_eq!(names.search_path, ["main"]);
    driver.close().await;
}
