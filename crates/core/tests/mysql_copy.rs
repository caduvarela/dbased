#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Copy as `INSERT` and `IN` list against a real MySQL (docs/PROJECT.md 22.5, 22.9 C3).

mod support;

use dbased_commands::{
    ConnectionSettings, Endpoint, PasswordSource, ServerEndpoint, ServerKind, TlsMode,
};
use secrecy::SecretString;
use support::PASSWORD;
use support::copy::{CopyTab, case};
use support::mysql::TestDatabase;

async fn open(database: &TestDatabase) -> CopyTab {
    let settings = ConnectionSettings {
        name: "mysql".into(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind: ServerKind::MySql,
            host: "127.0.0.1".into(),
            port: database.server.port,
            user: "root".into(),
            database: database.name.clone(),
            tls: TlsMode::Require,
            ca_file: None,
            ssh: None,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
        read_only: false,
    };
    CopyTab::open(
        settings,
        PasswordSource::Typed(SecretString::from(PASSWORD)),
    )
    .await
}

#[tokio::test]
async fn copied_inserts_and_in_lists_give_the_same_values() {
    let database = TestDatabase::create().await;
    let name = database.name.clone();
    let mut tab = open(&database).await;
    tab.execute(
        "CREATE TABLE matrix (id int PRIMARY KEY, flag boolean, tiny tinyint, big bigint, \
             huge bigint unsigned, exact decimal(38,10), single float, approximate double, \
             words text, fixed char(4), label varchar(100), bytes blob, packed varbinary(20), \
             bits bit(10), day date, moment datetime(6), stamp timestamp NULL, clock time(6), \
             years year, choice enum('a','b'), several set('x','y'), document json, \
             shape geometry); \
         CREATE TABLE copy_of_matrix LIKE matrix",
    )
    .await;
    tab.execute(
        "INSERT INTO matrix VALUES \
         (1, true, -128, 9223372036854775807, 18446744073709551615, \
             1234567890123456789.0123456789, 1.5, 0.1, \
             'o''neil \\\\ two\\nlines\\t\\0\\Z; -- ) é', 'ab', 'a\\\\', X'00ff275c', X'00', \
             b'1010101010', '2026-12-26', '2026-12-26 10:00:00.5', '2026-12-26 10:00:00', \
             '-838:59:59', 2026, 'b', 'x,y', '{\"a\": [1, null, \"''\", \"\\\\\\\\\"]}', \
             ST_GeomFromText('POINT(1 2)')), \
         (2, false, 0, -9223372036854775808, 0, -0.0000000001, -0.000001, -1e300, '', '', '', \
             X'', X'', b'0', '1000-01-01', '1000-01-01 00:00:00', NULL, '00:00:00', 1901, 'a', \
             '', '[]', NULL), \
         (3, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, \
             NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL)",
    )
    .await;
    let quoted = |table: &str| format!("`{name}`.`{table}`");
    tab.round_trip(
        ("matrix", &quoted("matrix")),
        ("copy_of_matrix", &quoted("copy_of_matrix")),
    )
    .await;
    tab.in_lists_find_their_rows(
        "matrix",
        &[
            "id",
            "flag",
            "tiny",
            "big",
            "huge",
            "exact",
            "approximate",
            "words",
            "fixed",
            "label",
            "bytes",
            "packed",
            "bits",
            "day",
            "moment",
            "stamp",
            "clock",
            "years",
            "choice",
            "several",
        ],
    )
    .await;
    tab.close().await;
}

#[tokio::test]
async fn an_insert_names_the_one_table_or_none() {
    let database = TestDatabase::create().await;
    let name = database.name.clone();
    let mut tab = open(&database).await;
    tab.execute(
        "CREATE TABLE users (id int, name text); \
         CREATE TABLE orders (id int, user_id int); \
         CREATE TABLE `a.b` (id int); \
         CREATE VIEW everyone AS SELECT id, name FROM users; \
         CREATE TEMPORARY TABLE scratch (id int); \
         INSERT INTO users VALUES (1, 'Ana'); INSERT INTO orders VALUES (1, 1); \
         INSERT INTO `a.b` VALUES (1); INSERT INTO scratch VALUES (1)",
    )
    .await;
    let quoted = |table: &str| format!("`{name}`.`{table}`");
    let (users, orders) = (quoted("users"), quoted("orders"));
    let none = "<table>";
    let cases = [
        case("SELECT * FROM users", &users, &["id", "name"]),
        case(
            "SELECT u.name AS n, u.id FROM users u",
            &users,
            &["name", "id"],
        ),
        case("SELECT name AS other FROM users", &users, &["name"]),
        case(
            "SELECT o.* FROM orders o JOIN users u ON u.id = o.user_id",
            &orders,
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
        // MySQL reports the view itself, which is what the statement names.
        case(
            "SELECT * FROM everyone",
            &quoted("everyone"),
            &["id", "name"],
        ),
        case(
            "SELECT * FROM (SELECT id, name FROM users) s",
            &users,
            &["id", "name"],
        ),
        case(
            "WITH c AS (SELECT id, name FROM users) SELECT * FROM c",
            &users,
            &["id", "name"],
        ),
        case(
            "SELECT id + 1 AS next, name FROM users",
            none,
            &["next", "name"],
        ),
        case("SELECT id, id AS again FROM users", none, &["id", "again"]),
        case("SELECT * FROM `a.b`", none, &["id"]),
        case("SELECT * FROM scratch", &quoted("scratch"), &["id"]),
    ];
    tab.check(&cases, '`').await;

    let (result, rows) = tab.query("SELECT * FROM orders").await;
    tab.execute("DROP TABLE orders").await;
    let head = tab.insert_head(result, 2, rows.len()).await;
    assert_eq!(head, format!("INSERT INTO {orders} (`id`, `user_id`)"));
    tab.close().await;
}
