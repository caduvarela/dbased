//! The MySQL name index over a real server (docs/PROJECT.md 14.3).

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::ObjectKind::{Function, Procedure, Table, View};
use dbased_core::DriverFactory;
use dbased_core::drivers::mysql::MysqlDriver;
use secrecy::SecretString;
use sqlx::Connection as _;
use support::mysql::{PASSWORD, TestDatabase};
use support::names::{objects_of, schema_names, total};

/// A second database and an empty one beside the test's own, named after it.
async fn catalog() -> (TestDatabase, String, String) {
    let database = TestDatabase::create().await;
    let other = format!("{}_other", database.name);
    let vacant = format!("{}_vacant", database.name);
    database
        .setup(&[
            "CREATE TABLE users (id INT PRIMARY KEY)",
            "CREATE VIEW everyone AS SELECT id FROM users",
            "CREATE FUNCTION twice(a INT) RETURNS INT DETERMINISTIC RETURN a * 2",
            "CREATE PROCEDURE archive() SELECT 1",
            &format!("CREATE DATABASE `{other}`"),
            &format!("CREATE DATABASE `{vacant}`"),
            &format!("CREATE TABLE `{other}`.invoices (id INT)"),
        ])
        .await;
    (database, other, vacant)
}

#[tokio::test]
async fn names_the_objects_of_every_user_database() {
    let (database, other, vacant) = catalog().await;
    let driver = MysqlDriver::connect(database.config()).await.unwrap();

    let names = driver.object_names(1000).await.unwrap();

    assert_eq!(
        objects_of(&names, &database.name),
        [
            ("archive", Procedure),
            ("everyone", View),
            ("twice", Function),
            ("users", Table),
        ]
    );
    assert_eq!(objects_of(&names, &other), [("invoices", Table)]);
    assert!(objects_of(&names, &vacant).is_empty());
    for system in ["information_schema", "mysql", "performance_schema", "sys"] {
        assert!(!schema_names(&names).contains(&system), "{system}");
    }
    assert_eq!(names.routines_error, None);

    let limited = driver.object_names(2).await.unwrap();
    assert_eq!(total(&limited), 2);
    assert!(limited.truncated);
    driver.close().await;
}

#[tokio::test]
async fn a_user_sees_only_what_they_were_granted() {
    let (database, other, _) = catalog().await;
    let user = format!("u{}", database.name);
    let mut admin = database.admin().await;
    for statement in [
        format!("CREATE USER '{user}'@'%' IDENTIFIED BY '{PASSWORD}'"),
        format!("GRANT SELECT ON `{other}`.* TO '{user}'@'%'"),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
            .execute(&mut admin)
            .await
            .unwrap();
    }
    admin.close().await.unwrap();
    let mut config = database.config();
    config.user = user;
    config.password = SecretString::from(PASSWORD);
    config.database = other.clone();
    let driver = MysqlDriver::connect(config).await.unwrap();

    let names = driver.object_names(1000).await.unwrap();

    assert_eq!(schema_names(&names), [other.as_str()]);
    assert_eq!(objects_of(&names, &other), [("invoices", Table)]);
    driver.close().await;
}
