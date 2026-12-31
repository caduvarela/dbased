#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Copy as `INSERT` and `IN` list against a real Postgres (docs/PROJECT.md 22.5, 22.9 C3).

mod support;

use dbased_commands::{
    ConnectionSettings, CopyFormat, CopyNote, Endpoint, PasswordSource, ServerEndpoint, ServerKind,
    TlsMode,
};
use secrecy::SecretString;
use support::copy::{CopyTab, case};
use support::{PASSWORD, TestDatabase};

async fn open(database: &TestDatabase) -> CopyTab {
    let settings = ConnectionSettings {
        name: "postgres".into(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind: ServerKind::Postgres,
            host: "127.0.0.1".into(),
            port: database.server.port,
            user: "postgres".into(),
            database: database.name.clone(),
            tls: TlsMode::Disable,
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
    let mut tab = open(&database).await;
    tab.execute(
        "CREATE TYPE mood AS ENUM ('sad', 'ok'); CREATE TYPE pair AS (a int, b text); \
         CREATE TABLE matrix (id int GENERATED ALWAYS AS IDENTITY PRIMARY KEY, \
             flag bool, small int2, big int8, exact numeric, float4 real, float8 float8, \
             words text, fixed char(4), bytes bytea, day date, moment timestamp, \
             zoned timestamptz, clock time, span interval, range int4range, list int[], \
             texts text[], feeling mood, composite pair, document jsonb, raw json, \
             token uuid, address inet, cash money, markup xml, spot point, \
             doubled int GENERATED ALWAYS AS (small * 2) STORED); \
         INSERT INTO matrix (flag, small, big, exact, float4, float8, words, fixed, bytes, day, \
             moment, zoned, clock, span, range, list, texts, feeling, composite, document, raw, \
             token, address, cash, markup, spot) VALUES \
         (true, -7, 9223372036854775807, 1234567890123456789012345.678900, 1.5, 0.1, \
             E'o''neil \\\\ two\\nlines\\t; -- )', 'ab', '\\x00ff27', '2026-12-26', \
             '2026-12-26 10:00:00.5', '2026-12-26 10:00:00+03', '23:59:59.999999', \
             '1 year 2 mons 3 days 04:05:06', '[1,5)', '{1,NULL,3}', '{\"a,b\",\"\\\"q\\\"\"}', 'ok', \
             ROW(1, 'x,y'), '{\"a\": [1, null, \"''\"]}', '{ \"b\" : 1 }', \
             'a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11', '192.168.0.1/24', 12.34, '<a b=\"c\">d</a>', \
             '(1.5,2)'), \
         (false, 0, -9223372036854775808, 'NaN', 'Infinity', '-Infinity', '', '', '\\x', \
             'infinity', '-infinity', 'infinity', '00:00', '-1 days', 'empty', '{}', '{}', 'sad', \
             ROW(NULL, NULL), 'null', '[]', '00000000-0000-0000-0000-000000000000', '::1', -1, \
             '<a/>', '(0,0)'), \
         (NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, \
             NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL); \
         CREATE TABLE copy_of_matrix (LIKE matrix INCLUDING ALL)",
    )
    .await;
    // @NOTE: `json` and `point` have no equality, so the rows are compared as decoded values.
    let copied = tab
        .round_trip(
            ("matrix", "\"public\".\"matrix\""),
            ("copy_of_matrix", "\"public\".\"copy_of_matrix\""),
        )
        .await;
    assert_eq!(copied.notes, [CopyNote::GeneratedLeftOut(1)]);
    assert!(
        copied.text.contains("OVERRIDING SYSTEM VALUE"),
        "{}",
        copied.text
    );
    tab.in_lists_find_their_rows(
        "matrix",
        &[
            "id", "flag", "small", "big", "exact", "float8", "words", "fixed", "bytes", "day",
            "moment", "zoned", "clock", "span", "range", "feeling", "document", "token", "address",
            "cash",
        ],
    )
    .await;
    tab.close().await;
}

#[tokio::test]
async fn an_insert_names_the_one_table_or_none() {
    let database = TestDatabase::create().await;
    let mut tab = open(&database).await;
    tab.execute(
        "CREATE TABLE users (id int, name text); \
         CREATE TABLE orders (id int, user_id int); \
         CREATE TABLE \"a.b\" (id int); \
         CREATE SCHEMA archive; CREATE TABLE archive.users (id int, name text); \
         CREATE VIEW everyone AS SELECT id, name FROM users; \
         CREATE TEMP TABLE scratch (id int); \
         INSERT INTO users VALUES (1, 'Ana'); INSERT INTO orders VALUES (1, 1); \
         INSERT INTO archive.users VALUES (1, 'Bia'); \
         INSERT INTO \"a.b\" VALUES (1); INSERT INTO scratch VALUES (1)",
    )
    .await;
    let users = "\"public\".\"users\"";
    let none = "<table>";
    let cases = [
        case("SELECT * FROM users", users, &["id", "name"]),
        case(
            "SELECT u.name AS n, u.id FROM users u",
            users,
            &["name", "id"],
        ),
        case("SELECT name AS other FROM users", users, &["name"]),
        case("SELECT users.id FROM public.users", users, &["id"]),
        case(
            "SELECT * FROM archive.users",
            "\"archive\".\"users\"",
            &["id", "name"],
        ),
        case(
            "SELECT o.* FROM orders o JOIN users u ON u.id = o.user_id",
            "\"public\".\"orders\"",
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
            "SELECT a.id FROM users a JOIN archive.users b ON a.id = b.id",
            none,
            &["id"],
        ),
        case(
            "SELECT id FROM users UNION SELECT id FROM orders",
            none,
            &["id"],
        ),
        case(
            "SELECT * FROM everyone",
            "\"public\".\"everyone\"",
            &["id", "name"],
        ),
        case(
            "SELECT * FROM (SELECT id, name FROM users) s",
            users,
            &["id", "name"],
        ),
        case(
            "WITH c AS (SELECT id, name FROM users) SELECT * FROM c",
            users,
            &["id", "name"],
        ),
        case(
            "SELECT id + 1 AS next, name FROM users",
            none,
            &["next", "name"],
        ),
        case("SELECT id, id AS again FROM users", none, &["id", "again"]),
        case("SELECT * FROM \"a.b\"", "\"public\".\"a.b\"", &["id"]),
        case("SELECT * FROM scratch", "\"pg_temp\".\"scratch\"", &["id"]),
    ];
    tab.check(&cases, '"').await;

    // Inside a transaction there is no early prepare, and the names still come.
    tab.execute("BEGIN").await;
    let (result, rows) = tab.query("SELECT * FROM users").await;
    let head = tab.insert_head(result, 2, rows.len()).await;
    assert_eq!(head, "INSERT INTO \"public\".\"users\" (\"id\", \"name\")");
    tab.execute("COMMIT").await;

    let (result, rows) = tab.query("SELECT * FROM orders").await;
    tab.execute("DROP TABLE orders").await;
    let head = tab.insert_head(result, 2, rows.len()).await;
    assert_eq!(head, "INSERT INTO <table> (\"id\", \"user_id\")");
    let (result, rows) = tab.query("SELECT name FROM users").await;
    let list = tab
        .copy(result, vec![0], rows.len(), CopyFormat::SqlInList)
        .await;
    assert_eq!(list.text, "('Ana')");
    tab.close().await;
}
