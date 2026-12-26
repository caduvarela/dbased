#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used)]

//! Sessions keep the `DateStyle` and `TimeZone` the server, database or role asks for, and
//! browsing and editing stay exact under any of them (docs/PROJECT.md 2.2, 13.1).

mod support;

use dbased_commands::{ApplyOutcome, ConnectionId, ServerKind, Value};
use dbased_core::drivers::postgres::PostgresDriver;
use dbased_core::{DriverFactory as _, Session};
use sqlx::Connection as _;
use support::browse::{identity, update};
use support::rig::Rig;
use support::{PASSWORD, TestDatabase, run};

async fn exec(database: &TestDatabase, statements: &[&str]) {
    let mut connection = database.connection().await;
    for statement in statements {
        sqlx::raw_sql(sqlx::AssertSqlSafe((*statement).to_owned()))
            .execute(&mut connection)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
    connection.close().await.ok();
}

async fn configure(database: &TestDatabase, style: &str, zone: &str) {
    let name = &database.name;
    exec(
        database,
        &[
            &format!("ALTER DATABASE \"{name}\" SET datestyle = '{style}'"),
            &format!("ALTER DATABASE \"{name}\" SET timezone = '{zone}'"),
        ],
    )
    .await;
}

async fn cell(session: &mut Box<dyn Session>, sql: &str) -> String {
    let collected = run(session, sql).await;
    assert_eq!(collected.outcome.server_error, None, "{sql}");
    match collected.rows.first().and_then(|row| row.first()) {
        Some(
            Value::Text(text) | Value::Date(text) | Value::Timestamp(text) | Value::Unknown(text),
        ) => text.clone(),
        other => panic!("{sql}: {other:?}"),
    }
}

/// A new session reads `05/03/2024` as 5 March and stays on the zone through `RESET`.
async fn assert_day_first_and_sao_paulo(config: dbased_core::drivers::postgres::PostgresConfig) {
    let driver = PostgresDriver::connect(config).await.unwrap();
    let mut session = driver.open_session().await.unwrap();

    assert_eq!(cell(&mut session, "SHOW datestyle").await, "SQL, DMY");
    assert_eq!(
        cell(&mut session, "SHOW timezone").await,
        "America/Sao_Paulo"
    );
    let month = "SELECT to_char('05/03/2024'::date, 'YYYY-MM-DD')";
    assert_eq!(cell(&mut session, month).await, "2024-03-05");
    run(&mut session, "RESET ALL").await;
    assert_eq!(
        cell(&mut session, "SHOW timezone").await,
        "America/Sao_Paulo"
    );
    assert_eq!(cell(&mut session, month).await, "2024-03-05");

    session.close().await;
    driver.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_takes_the_server_configuration() {
    let database = TestDatabase::create_tls().await;

    assert_day_first_and_sao_paulo(database.config()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_takes_the_database_configuration() {
    let database = TestDatabase::create().await;
    configure(&database, "SQL, DMY", "America/Sao_Paulo").await;

    assert_day_first_and_sao_paulo(database.config()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_takes_the_role_configuration() {
    let database = TestDatabase::create().await;
    // @NOTE: roles belong to the whole server, so the name is the database's.
    let role = format!("role_{}", database.name);
    exec(
        &database,
        &[
            &format!("CREATE ROLE {role} LOGIN PASSWORD '{PASSWORD}'"),
            &format!("ALTER ROLE {role} SET datestyle = 'SQL, DMY'"),
            &format!("ALTER ROLE {role} SET timezone = 'America/Sao_Paulo'"),
        ],
    )
    .await;
    let mut config = database.config();
    config.user = role;

    assert_day_first_and_sao_paulo(config).await;
}

async fn rig_for(database: &TestDatabase) -> (Rig, ConnectionId) {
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
    (rig, connection)
}

/// Browses a table keyed by a timestamp and edits it under the given server settings.
async fn browse_and_edit_under(style: &str, zone: &str) {
    let database = TestDatabase::create().await;
    exec(
        &database,
        &[
            "CREATE TABLE events (at timestamptz PRIMARY KEY, day date, note text)",
            "INSERT INTO events VALUES ('2024-03-05 10:30:00+00', '2024-03-05', 'first')",
        ],
    )
    .await;
    configure(&database, style, zone).await;
    let (mut rig, connection) = rig_for(&database).await;

    let opened = rig.open_ok(1, connection, "public", "events").await;
    let rows = rig.all_rows(opened.info.result, opened.rows).await;
    let day = Value::Date("2024-03-05".into());
    assert_eq!(rows[0][1], day, "{style}");

    let preview = rig
        .preview_sql(1, identity(vec![update(0, &[(2, "previewed")])]))
        .await;
    let outcome = rig
        .apply_outcome(1, identity(vec![update(0, &[(1, "06/03/2024")])]))
        .await;
    assert!(
        matches!(outcome, ApplyOutcome::Applied { .. }),
        "{style}: {outcome:?}"
    );

    // @NOTE: the preview is SQL the user may run, so it must mean the same in their session.
    let mut user = database.connection().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(preview))
        .execute(&mut user)
        .await
        .unwrap();
    let stored: String = sqlx::query_scalar(
        "SELECT to_char(day, 'YYYY-MM-DD') || ' ' || note FROM events \
         WHERE at = '2024-03-05 10:30:00+00'",
    )
    .fetch_one(&mut user)
    .await
    .unwrap();
    assert_eq!(stored, "2024-03-06 previewed", "{style}");
    user.close().await.ok();
    rig.close().await;
}

// @NOTE: in `SQL` and `German` output Kolkata's offset prints as `IST`, which the server reads
// back as Israel's, so browsed values must not use those styles.
#[tokio::test(flavor = "multi_thread")]
async fn edits_match_their_rows_under_the_sql_day_first_style() {
    browse_and_edit_under("SQL, DMY", "Asia/Kolkata").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edits_match_their_rows_under_the_german_style() {
    browse_and_edit_under("German", "America/Sao_Paulo").await;
}
