//! What Postgres 18 changed, as the lists, the grid and a copy see it (docs/PROJECT.md 19.2,
//! 13.2, 22.5). Each test ends at once on an older server; the DDL is in `postgres_ddl.rs`.

#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dbased_commands::{
    ColumnExtra, ColumnReadOnly, ConnectionSettings, CopyNote, DetailObject, DetailSection,
    Details, Endpoint, KeyState, PasswordSource, ServerEndpoint, ServerKind, TableName, TlsMode,
    Value,
};
use dbased_core::browse::{PageCursor, ShapeIdentity};
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{Driver, DriverFactory, TableRef};
use secrecy::SecretString;
use sqlx::Connection as _;
use support::copy::CopyTab;
use support::details_corpus::run_script;
use support::details_corpus_18::server_major;
use support::{PASSWORD, TestDatabase};

async fn newest_database(setup: &str) -> Option<TestDatabase> {
    let database = TestDatabase::create().await;
    let mut connection = database.connection().await;
    let newest = server_major(&mut connection).await >= 18;
    if newest {
        run_script(&mut connection, setup).await;
    }
    connection.close().await.unwrap();
    newest.then_some(database)
}

async fn details(driver: &dyn Driver, name: &str, section: DetailSection) -> Details {
    let object = DetailObject::Relation(TableName {
        schema: "public".to_owned(),
        name: name.to_owned(),
    });
    driver.details(&object, section).await.unwrap()
}

const LISTS: &str = r#"
CREATE TABLE listed (
    id int4range,
    during daterange,
    base integer,
    computed integer GENERATED ALWAYS AS (base * 2),
    kept integer GENERATED ALWAYS AS (base * 3) STORED,
    unproven integer,
    CONSTRAINT listed_pkey PRIMARY KEY (id, during WITHOUT OVERLAPS),
    CONSTRAINT listed_said CHECK (base > 0) NOT ENFORCED,
    CONSTRAINT listed_period FOREIGN KEY (id, PERIOD during) REFERENCES listed (id, PERIOD during)
);
ALTER TABLE listed ADD CONSTRAINT unproven_required NOT NULL unproven NOT VALID;
"#;

#[tokio::test]
async fn the_lists_say_what_is_virtual_unproven_unenforced_and_temporal() {
    let Some(database) = newest_database(LISTS).await else {
        return;
    };
    let driver = PostgresDriver::connect(database.config()).await.unwrap();

    let Details::Columns { columns, .. } =
        details(driver.as_ref(), "listed", DetailSection::Columns).await
    else {
        panic!("no columns");
    };
    let extras = |name: &str| {
        let column = columns.iter().find(|column| column.name == name).unwrap();
        column.extras.clone()
    };
    let generated = |expression: &str, stored| ColumnExtra::Generated {
        expression: Some(expression.to_owned()),
        stored,
    };
    assert_eq!(extras("computed"), [generated("base * 2", false)]);
    assert_eq!(extras("kept"), [generated("base * 3", true)]);
    assert_eq!(extras("unproven"), [ColumnExtra::NotNullNotValidated]);
    assert_eq!(extras("id"), []);

    let Details::Keys { own, .. } = details(driver.as_ref(), "listed", DetailSection::Keys).await
    else {
        panic!("no keys");
    };
    let states: Vec<_> = own
        .iter()
        .map(|key| (key.name.as_deref().unwrap(), key.states.clone()))
        .collect();
    assert_eq!(
        states,
        [
            ("listed_pkey", vec![KeyState::Temporal]),
            ("listed_period", vec![KeyState::Temporal]),
            ("listed_said", vec![KeyState::NotEnforced]),
        ]
    );
    driver.close().await;
}

const GRID: &str = r#"
CREATE TABLE computed (id integer PRIMARY KEY, computed integer GENERATED ALWAYS AS (id * 2));
INSERT INTO computed (id) VALUES (4);
CREATE TABLE unproven (code integer UNIQUE);
INSERT INTO unproven VALUES (NULL), (NULL);
ALTER TABLE unproven ADD NOT NULL code NOT VALID;
CREATE TABLE periods (id int4range, during daterange, PRIMARY KEY (id, during WITHOUT OVERLAPS));
"#;

#[tokio::test]
async fn the_grid_reads_virtual_columns_and_trusts_no_unproven_key() {
    let Some(database) = newest_database(GRID).await else {
        return;
    };
    let driver = PostgresDriver::connect(database.config()).await.unwrap();
    let describe = |name: &str| {
        let table = TableRef {
            schema: "public".to_owned(),
            name: name.to_owned(),
        };
        let driver = &driver;
        async move { driver.describe_table(&table).await.unwrap() }
    };

    let computed = describe("computed").await;
    assert_eq!(
        computed.columns[1].read_only,
        Some(ColumnReadOnly::Generated)
    );
    let page = driver
        .fetch_browse_page(&computed, &PageCursor::Start, 10)
        .await
        .unwrap();
    assert_eq!(page.rows[0].values, [Value::Int(4), Value::Int(8)]);

    let unproven = describe("unproven").await;
    assert!(unproven.columns[0].nullable);
    assert_eq!(unproven.identity, ShapeIdentity::None);

    let periods = describe("periods").await;
    assert_eq!(
        periods.identity,
        ShapeIdentity::PrimaryKey {
            columns: vec![0, 1]
        }
    );
    driver.close().await;
}

#[tokio::test]
async fn a_copied_insert_leaves_a_virtual_column_out() {
    let Some(database) = newest_database("SELECT 1").await else {
        return;
    };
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
    let password = PasswordSource::Typed(SecretString::from(PASSWORD));
    let mut tab = CopyTab::open(settings, password).await;
    tab.execute(
        "CREATE TABLE source (id int, computed int GENERATED ALWAYS AS (id * 2)); \
         CREATE TABLE target (LIKE source INCLUDING ALL); \
         INSERT INTO source (id) VALUES (1), (2)",
    )
    .await;

    let copied = tab
        .round_trip(
            ("source", "\"public\".\"source\""),
            ("target", "\"public\".\"target\""),
        )
        .await;

    assert_eq!(copied.notes, [CopyNote::GeneratedLeftOut(1)]);
    tab.close().await;
}
