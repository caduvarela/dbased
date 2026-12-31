#![allow(clippy::unwrap_used)]

//! Copy as `INSERT` and `IN` list against real SQLite files (docs/PROJECT.md 22.5, 22.9 C3).
//! No container is needed.

mod support;

use dbased_commands::{ConnectionSettings, CopyFormat, Endpoint, FileEndpoint, PasswordSource};
use support::copy::{CopyTab, case};
use tempfile::TempDir;

const TABLE: &str = "(id INTEGER PRIMARY KEY, whole INTEGER, big INTEGER, fraction REAL, \
                     exact NUMERIC, words TEXT, bytes BLOB, flag BOOLEAN, day DATE, \
                     moment DATETIME, document JSON, loose)";

async fn open() -> (CopyTab, TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("database.db");
    std::fs::File::create(&path).unwrap();
    let settings = ConnectionSettings {
        name: "sqlite".into(),
        endpoint: Endpoint::File(FileEndpoint {
            path,
            read_only: false,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
    };
    (
        CopyTab::open(settings, PasswordSource::Saved).await,
        directory,
    )
}

#[tokio::test]
async fn copied_inserts_and_in_lists_give_the_same_values() {
    let (mut tab, _directory) = open().await;
    tab.execute(&format!(
        "CREATE TABLE matrix {TABLE}; CREATE TABLE copy_of_matrix {TABLE}; \
         INSERT INTO matrix VALUES \
         (1, -7, 9223372036854775807, 1.5, 12.34, 'o''neil', X'00ff27', 1, '2026-12-26', \
          '2026-12-26 10:00:00.5', '{{\"a\": [1, null, \"''\"]}}', 'a\\b'), \
         (2, 0, -9223372036854775808, -0.000001, 0, '', X'', 0, '0000-00-00', '', '[]', 9e999), \
         (3, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL), \
         (4, 1, 2, 1e300, '007', 'two' || char(10) || 'lines' || char(9) || '; -- ) ', X'01', 1, \
          'ação', '日本', 'null', X'ab'), \
         (5, 2, 3, -9e999, 1.0, '<table>', X'5c', 0, '1', '2', '3', -5)"
    ))
    .await;
    tab.round_trip(
        ("matrix", "\"main\".\"matrix\""),
        ("copy_of_matrix", "\"main\".\"copy_of_matrix\""),
    )
    .await;
    tab.in_lists_find_their_rows(
        "matrix",
        &[
            "id", "whole", "big", "fraction", "exact", "words", "bytes", "flag", "day", "loose",
        ],
    )
    .await;
    tab.close().await;
}

#[tokio::test]
async fn an_insert_names_the_one_table_or_none() {
    let (mut tab, _directory) = open().await;
    tab.execute(
        "CREATE TABLE users (id INTEGER, name TEXT); \
         CREATE TABLE orders (id INTEGER, user_id INTEGER); \
         CREATE TABLE \"a.b\" (id INTEGER); \
         CREATE VIEW everyone AS SELECT id, name FROM users; \
         CREATE VIEW both_ids AS SELECT id FROM users UNION ALL SELECT id FROM orders; \
         CREATE TEMP TABLE scratch (id INTEGER); \
         INSERT INTO users VALUES (1, 'Ana'); INSERT INTO orders VALUES (1, 1); \
         INSERT INTO \"a.b\" VALUES (1); INSERT INTO scratch VALUES (1)",
    )
    .await;
    let users = "\"main\".\"users\"";
    let none = "<table>";
    let cases = [
        case("SELECT * FROM users", users, &["id", "name"]),
        case(
            "SELECT u.name AS n, u.id FROM users u",
            users,
            &["name", "id"],
        ),
        case("SELECT name AS other FROM users", users, &["name"]),
        case("SELECT users.id FROM main.users", users, &["id"]),
        // @NOTE: with a second source, a view on the same table could not be told apart.
        case(
            "SELECT o.* FROM orders o JOIN users u ON u.id = o.user_id",
            none,
            &["id", "user_id"],
        ),
        case(
            "SELECT o.id, u.name FROM orders o JOIN users u ON u.id = o.user_id",
            none,
            &["id", "name"],
        ),
        case(
            "SELECT a.id FROM users a JOIN users b ON a.id = b.id",
            none,
            &["id"],
        ),
        case(
            "SELECT id FROM users UNION SELECT id FROM orders",
            none,
            &["id"],
        ),
        case("SELECT * FROM everyone", none, &["id", "name"]),
        case("SELECT * FROM both_ids", none, &["id"]),
        case(
            "SELECT * FROM both_ids WHERE id IN (SELECT id FROM users)",
            none,
            &["id"],
        ),
        case(
            "SELECT * FROM (SELECT id, name FROM users) s",
            none,
            &["id", "name"],
        ),
        case(
            "WITH c AS (SELECT id, name FROM users) SELECT * FROM c",
            none,
            &["id", "name"],
        ),
        case(
            "SELECT id + 1 AS next, name FROM users",
            none,
            &["next", "name"],
        ),
        case("SELECT id, id AS again FROM users", none, &["id", "again"]),
        case("SELECT * FROM \"a.b\"", none, &["id"]),
        case("SELECT * FROM scratch", none, &["id"]),
    ];
    tab.check(&cases, '"').await;

    // A dropped table keeps its name, which is still the one the rows came from.
    let (result, rows) = tab.query("SELECT * FROM orders").await;
    tab.execute("DROP TABLE orders").await;
    let head = tab.insert_head(result, 2, rows.len()).await;
    assert_eq!(
        head,
        "INSERT INTO \"main\".\"orders\" (\"id\", \"user_id\")"
    );
    let (result, rows) = tab.query("SELECT name FROM users").await;
    let list = tab
        .copy(result, vec![0], rows.len(), CopyFormat::SqlInList)
        .await;
    assert_eq!(list.text, "('Ana')");
    tab.close().await;
}
