#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Filtered browses, their export and the origin of result columns, on real databases
//! (docs/PROJECT.md 33.1).

mod support;

use dbased_commands::{ConnectionId, ServerKind, Value};
use dbased_core::browse::{PageCursor, check_filter, page_template};
use dbased_core::drivers::mysql::MysqlDriver;
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{Driver, DriverFactory, TableRef};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{AssertSqlSafe, Connection as _, Row as _, SqliteConnection};
use support::filtering::{self, expected, filter};
use support::rig::Rig;
use support::sqlite::Database;
use support::{PASSWORD, TestDatabase, mysql};

async fn shared_behaviour(
    rig: &mut Rig,
    connection: ConnectionId,
    schema: &str,
    orders_schema: &str,
    number_is_checked: bool,
) {
    filtering::keys_open_their_row(rig, connection, schema, orders_schema).await;
    filtering::paging_and_sort_keep_the_filter(rig, connection, orders_schema).await;
    filtering::values_stay_values(rig, connection, orders_schema, number_is_checked).await;
    filtering::export_writes_the_filtered_rows(rig, connection, orders_schema).await;
}

/// The plan of the statement the browse sends for `user_id = 7`, its value written in.
async fn filtered_statement(driver: &dyn Driver, schema: &str) -> String {
    let dialect = driver.edit_dialect().unwrap();
    let table = TableRef {
        schema: schema.into(),
        name: "orders".into(),
    };
    let mut shape = driver.describe_table(&table).await.unwrap();
    let wanted = filter(&[("user_id", Value::Int(8))]);
    shape.filter = check_filter(dialect, &shape, &wanted).unwrap();
    page_template(dialect, &shape, &PageCursor::Start, 200).render(dialect)
}

async fn postgres() -> (TestDatabase, Rig, ConnectionId) {
    let database = TestDatabase::create().await;
    let mut admin = database.connection().await;
    let mut statements = vec![
        "CREATE SCHEMA other".to_owned(),
        "CREATE TYPE mood AS ENUM ('sad', 'happy')".to_owned(),
    ];
    statements.extend(filtering::setup("other"));
    statements.extend([
        "CREATE INDEX orders_user ON other.orders (user_id)".to_owned(),
        "ANALYZE".to_owned(),
        "CREATE TABLE kinds (id bigint PRIMARY KEY, u uuid, at timestamptz, born date, \
         amount numeric(10,2), ratio real, flag boolean, code char(5), state mood, raw bytea, \
         words text, span interval, doc jsonb, tags int[])"
            .to_owned(),
        "INSERT INTO kinds VALUES (9223372036854775807, \
         '00000000-0000-4000-8000-000000000001', '2024-02-29 13:14:15.123456+00', '2024-02-29', \
         12345.60, 1.1, true, 'ab', 'happy', '\\x00ff', ''' OR 1=1 \\ \"', '1 day 02:00:00', \
         '{\"a\": 1}', '{1,2}')"
            .to_owned(),
        "CREATE VIEW seen AS SELECT id, note FROM other.orders".to_owned(),
    ]);
    for statement in statements {
        sqlx::raw_sql(AssertSqlSafe(statement))
            .execute(&mut admin)
            .await
            .unwrap();
    }
    let mut rig = Rig::start().await;
    let connection = rig
        .connect_server(
            ServerKind::Postgres,
            database.server.port,
            "postgres",
            &database.name,
            PASSWORD,
            database.tls_mode(),
        )
        .await;
    (database, rig, connection)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_postgres_browse_is_filtered_and_exported() {
    let (database, mut rig, connection) = postgres().await;

    shared_behaviour(&mut rig, connection, "public", "other", true).await;
    filtering::every_loaded_value_finds_its_row(&mut rig, connection, ("public", "kinds"), &[])
        .await;

    let driver = PostgresDriver::connect(database.config()).await.unwrap();
    let statement = filtered_statement(driver.as_ref(), "other").await;
    let mut admin = database.connection().await;
    let plan: Vec<String> = sqlx::query_scalar(AssertSqlSafe(format!("EXPLAIN {statement}")))
        .fetch_all(&mut admin)
        .await
        .unwrap();
    assert!(plan.join("\n").contains("orders_user"), "{plan:?}");
    driver.close().await;
    rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_postgres_result_tells_where_its_columns_come_from() {
    let (_database, mut rig, connection) = postgres().await;

    let joined = filtering::origins(
        &mut rig,
        connection,
        "SELECT o.id, o.user_id AS who, u.name, 1, o.total + 1 FROM other.orders o \
         JOIN users u ON u.id = o.user_id",
    )
    .await;
    assert_eq!(
        joined,
        expected(&[
            Some(("other.orders.id", true)),
            Some(("other.orders.user_id", true)),
            Some(("public.users.name", true)),
            None,
            None,
        ])
    );
    let twice = "SELECT a.id, b.id FROM users a, users b";
    let twice = filtering::origins(&mut rig, connection, twice).await;
    let user = Some(("public.users.id", false));
    assert_eq!(twice, expected(&[user, user]));
    let combined = "SELECT id FROM users UNION ALL SELECT id FROM other.orders";
    let combined = filtering::origins(&mut rig, connection, combined).await;
    assert_eq!(combined, expected(&[None]));
    // A view reports itself.
    let view = filtering::origins(&mut rig, connection, "SELECT note FROM seen").await;
    assert_eq!(view, expected(&[Some(("public.seen.note", true))]));
    rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mysql_browse_is_filtered_and_exported() {
    let database = mysql::TestDatabase::create_without_tls().await;
    let other = format!("{}_other", database.name);
    let mut statements = vec![format!("CREATE DATABASE `{other}`")];
    statements.extend(filtering::setup(&other));
    statements.extend([
        format!("CREATE INDEX orders_user ON {other}.orders (user_id)"),
        format!("ANALYZE TABLE {other}.orders"),
        "CREATE TABLE kinds (id BIGINT UNSIGNED PRIMARY KEY, small TINYINT(1), \
         amount DECIMAL(10,2), ratio DOUBLE, at DATETIME(6), stamped TIMESTAMP(3) NULL, \
         born DATE, spent TIME, made YEAR, code CHAR(5), words VARCHAR(40), \
         state ENUM('sad','happy'), tags SET('a','b'), raw VARBINARY(16), bits BIT(8), \
         doc JSON)"
            .to_owned(),
        "INSERT INTO kinds VALUES (18446744073709551615, 1, 12345.60, 1.25, \
         '2024-02-29 13:14:15.123456', '2024-02-29 13:14:15.125', '2024-02-29', '-30:00:01', \
         2024, 'ab', ''' OR 1=1', 'happy', 'a,b', X'00FF', b'101', '{\"a\": 1}')"
            .to_owned(),
    ]);
    let statements: Vec<&str> = statements.iter().map(String::as_str).collect();
    database.setup(&statements).await;
    let mut rig = Rig::start().await;
    let connection = rig
        .connect_server(
            ServerKind::MySql,
            database.server.port,
            "root",
            &database.name,
            mysql::PASSWORD,
            database.config().tls,
        )
        .await;

    shared_behaviour(&mut rig, connection, &database.name, &other, true).await;
    filtering::every_loaded_value_finds_its_row(
        &mut rig,
        connection,
        (&database.name, "kinds"),
        &[],
    )
    .await;

    let sql = format!("SELECT o.user_id, 1 FROM {other}.orders o LIMIT 1");
    let origins = filtering::origins(&mut rig, connection, &sql).await;
    let user = format!("{other}.orders.user_id");
    assert_eq!(origins, expected(&[Some((&user, true)), None]));

    let driver = MysqlDriver::connect(database.config()).await.unwrap();
    let statement = filtered_statement(driver.as_ref(), &other).await;
    let mut admin = database.connection().await;
    let plan = sqlx::query(AssertSqlSafe(format!("EXPLAIN {statement}")))
        .fetch_one(&mut admin)
        .await
        .unwrap();
    let key: Option<Vec<u8>> = plan.try_get_unchecked("key").unwrap();
    assert_eq!(key.as_deref(), Some(b"orders_user".as_slice()));
    driver.close().await;
    rig.close().await;
}

#[tokio::test]
async fn a_sqlite_browse_is_filtered_and_exported() {
    let database = Database::create().await;
    let options = SqliteConnectOptions::new().filename(&database.path);
    let mut admin = SqliteConnection::connect_with(&options).await.unwrap();
    let mut statements = filtering::setup("main");
    statements.extend([
        "CREATE TABLE kinds (id INTEGER PRIMARY KEY, ratio REAL, words TEXT, raw BLOB, loose)"
            .to_owned(),
        "INSERT INTO kinds VALUES (1, 1.25, ''' OR 1=1', X'00FF', 7)".to_owned(),
    ]);
    for statement in statements {
        sqlx::raw_sql(AssertSqlSafe(statement))
            .execute(&mut admin)
            .await
            .unwrap();
    }
    admin.close().await.unwrap();
    let mut rig = Rig::start().await;
    let connection = rig.connect_file(&database.path, false).await;

    // @NOTE: a SQLite column holds any type, so a text in a number column is only not found.
    shared_behaviour(&mut rig, connection, "main", "main", false).await;
    filtering::every_loaded_value_finds_its_row(&mut rig, connection, ("main", "kinds"), &[]).await;

    let joined = "SELECT o.user_id, u.name, 1 FROM orders o JOIN users u ON u.id = o.user_id";
    let origins = filtering::origins(&mut rig, connection, joined).await;
    assert_eq!(
        origins,
        expected(&[
            Some(("main.orders.user_id", false)),
            Some(("main.users.name", false)),
            None,
        ])
    );
    let one = filtering::origins(&mut rig, connection, "SELECT user_id FROM orders").await;
    assert_eq!(one, expected(&[Some(("main.orders.user_id", true))]));
    let combined = "SELECT id FROM users EXCEPT SELECT user_id FROM orders";
    let combined = filtering::origins(&mut rig, connection, combined).await;
    assert_eq!(combined, expected(&[None]));
    rig.close().await;
}
