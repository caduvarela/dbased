#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The answer about a session's time limits is asked once and remembered until it may have
//! changed, and a stale one never shows as a failed pause (docs/PROJECT.md 26.1).

mod support;

use std::time::Duration;

use dbased_commands::{Command, Event, ResultStatus, ServerKind};
use sqlx::{Connection as _, MySqlConnection};
use support::portions::{
    BIG, PORTION, TAB, Tab, finished, first_result, mysql_tab, numbers_from, postgres_tab,
    replaced, server_settings,
};
use support::{PASSWORD, TestDatabase, proxy};

/// Long enough for a portion to arrive on a slow machine, and a silence well past it.
const LIMIT_MS: u64 = 3_000;
const SILENCE: Duration = Duration::from_secs(5);
/// The statement stalls at row 300, the first time only, so the server's limit ends it while
/// it is paused, whatever the sockets hold.
const STALLS: &str = "SELECT n, stall(n), repeat('x', 1000) FROM generate_series(1, 5000) AS n";
const MYSQL_STALLS: &str = "SELECT n, stall(n), REPEAT('x', 1000) FROM nums ORDER BY n";
/// Past the row that stalls.
const FAR: u64 = 1_000;

fn limiting_functions() -> String {
    format!(
        "CREATE SEQUENCE stalls; \
         CREATE FUNCTION stall(n int) RETURNS void LANGUAGE plpgsql AS \
         $$ BEGIN IF n = 300 THEN IF nextval('stalls') = 1 THEN PERFORM pg_sleep(60); \
         END IF; END IF; END $$; \
         CREATE FUNCTION limit_statements() RETURNS int LANGUAGE sql AS \
         $$ SELECT set_config('statement_timeout', '{LIMIT_MS}', false); SELECT 1 $$; \
         CREATE FUNCTION limit_transactions() RETURNS int LANGUAGE sql AS \
         $$ SELECT set_config('transaction_timeout', '{LIMIT_MS}', false); SELECT 1 $$"
    )
}

async fn postgres_through_proxy() -> (TestDatabase, Tab, proxy::Sent) {
    let database = TestDatabase::create().await;
    let mut admin = database.connection().await;
    sqlx::raw_sql(
        "CREATE TABLE big AS SELECT g AS n, repeat('x', 1000) AS filler \
         FROM generate_series(1, 40000) g; \
         CREATE TABLE kept (n int)",
    )
    .execute(&mut admin)
    .await
    .unwrap();
    admin.close().await.unwrap();
    let (port, sent) = proxy::postgres(database.server.port).await;
    let settings = server_settings(ServerKind::Postgres, port, "postgres", &database.name);
    let tab = Tab::open(settings, Some(PASSWORD), 120).await;
    (database, tab, sent)
}

#[tokio::test]
async fn postgres_asks_about_time_limits_only_when_they_may_have_changed() {
    let (_database, mut tab, sent) = postgres_through_proxy().await;
    let asked = "SHOW statement_timeout";

    tab.run(BIG).await;
    assert_eq!(sent.count(asked), 1, "a new session");
    tab.run(BIG).await;
    tab.run("SELECT n FROM big").await;
    tab.run("SHOW search_path").await;
    tab.run(BIG).await;
    assert_eq!(sent.count(asked), 0, "only reads since");
    for changing in ["SET work_mem = '8MB'", "INSERT INTO kept VALUES (1)"] {
        tab.run(changing).await;
        tab.run(BIG).await;
        tab.run(BIG).await;
        assert_eq!(sent.count(asked), 1, "after {changing}");
    }
    tab.run("BEGIN").await;
    tab.run(BIG).await;
    tab.run(BIG).await;
    assert_eq!(sent.count(asked), 2, "always inside a transaction");
    tab.run("ROLLBACK").await;
    tab.run(BIG).await;
    assert_eq!(sent.count(asked), 1, "after the transaction");

    tab.disconnect().await;
    let id = tab.connection;
    tab.rig
        .ask(|request| Command::Connect {
            request,
            id,
            password: dbased_commands::PasswordSource::Typed(PASSWORD.to_owned().into()),
            ssh_secret: dbased_commands::PasswordSource::Saved,
        })
        .await;
    tab.run(BIG).await;
    assert_eq!(sent.count(asked), 1, "after a reconnect");
    tab.rig.close().await;
}

/// A limit set by a function, which the text does not show, after the answer was remembered.
/// `rerun` is how the second run ends: on the same session it sees the limit and closes, on a
/// new one, which has none, it waits again.
async fn a_stale_answer_runs_again(
    tab: &mut Tab,
    function: &str,
    stalls: &str,
    rerun: ResultStatus,
) {
    tab.run(BIG).await;
    tab.run(&format!("SELECT {function}()")).await;
    let events = tab.run(stalls).await;
    assert_eq!(finished(&events), [(ResultStatus::Paused, PORTION)]);
    let result = first_result(&events);
    tokio::time::sleep(SILENCE).await;

    let more = tab.more(result, Some(FAR)).await;

    assert!(replaced(&more), "{function}: {more:?}");
    assert_eq!(finished(&more), [(rerun, PORTION + FAR)]);
    let shown = more.iter().any(|event| match event {
        // A portion closed on MySQL carries the server's note of our own kill.
        Event::ResultFinished { outcome, .. } => outcome.status == ResultStatus::Failed,
        Event::Error { .. } | Event::RequestFailed { .. } => true,
        _ => false,
    });
    assert!(!shown, "{function}: {more:?}");
    assert_eq!(tab.numbers(result, 0, 100).await, numbers_from(1, 100));
}

#[tokio::test]
async fn postgres_a_pause_stopped_by_a_hidden_limit_runs_again() {
    let (database, mut tab) = postgres_tab(120).await;
    let mut admin = database.connection().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(limiting_functions()))
        .execute(&mut admin)
        .await
        .unwrap();

    a_stale_answer_runs_again(&mut tab, "limit_statements", STALLS, ResultStatus::MoreRows).await;
    tab.run("SET statement_timeout = 0").await;
    sqlx::raw_sql("ALTER SEQUENCE stalls RESTART")
        .execute(&mut admin)
        .await
        .unwrap();
    // This one ends the session too.
    a_stale_answer_runs_again(&mut tab, "limit_transactions", STALLS, ResultStatus::Paused).await;
    tab.rig.send(Command::CloseTab { tab: TAB }).await;
    tab.rig.close().await;
}

async fn asked_of_mysql(log: &mut MySqlConnection) -> i64 {
    let question = "SELECT COUNT(*) FROM mysql.general_log \
                    WHERE CONVERT(argument USING utf8mb4) = 'SELECT @@SESSION.max_execution_time'";
    let count: i64 = sqlx::query_scalar(question)
        .fetch_one(&mut *log)
        .await
        .unwrap();
    sqlx::raw_sql("TRUNCATE TABLE mysql.general_log")
        .execute(log)
        .await
        .unwrap();
    count
}

#[tokio::test]
async fn mysql_asks_only_when_needed_and_a_hidden_limit_runs_again() {
    let (database, mut tab) = mysql_tab(120).await;
    let function = format!(
        "CREATE FUNCTION limit_statements() RETURNS INT DETERMINISTIC \
         BEGIN SET SESSION max_execution_time = {LIMIT_MS}; RETURN 1; END"
    );
    let stall = "CREATE FUNCTION stall(n INT) RETURNS INT DETERMINISTIC BEGIN \
                 IF n = 300 AND @stalled IS NULL THEN SET @stalled = 1; DO SLEEP(60); END IF; \
                 RETURN n; END";
    database
        .setup(&["CREATE TABLE kept (n int)", &function, stall])
        .await;
    let mut log = database.connection().await;
    for set in [
        "SET GLOBAL log_output = 'TABLE'",
        "SET GLOBAL general_log = 'ON'",
    ] {
        sqlx::raw_sql(set).execute(&mut log).await.unwrap();
    }
    asked_of_mysql(&mut log).await;

    tab.run(BIG).await;
    tab.run(BIG).await;
    tab.run("SELECT 1").await;
    tab.run(BIG).await;
    assert_eq!(
        asked_of_mysql(&mut log).await,
        1,
        "only reads since the first"
    );
    for changing in ["SET @a = 1", "INSERT INTO kept VALUES (1)"] {
        tab.run(changing).await;
        tab.run(BIG).await;
        tab.run(BIG).await;
        assert_eq!(asked_of_mysql(&mut log).await, 1, "after {changing}");
    }
    tab.run("START TRANSACTION").await;
    tab.run(BIG).await;
    tab.run(BIG).await;
    assert_eq!(
        asked_of_mysql(&mut log).await,
        2,
        "always inside a transaction"
    );
    tab.run("ROLLBACK").await;

    a_stale_answer_runs_again(
        &mut tab,
        "limit_statements",
        MYSQL_STALLS,
        ResultStatus::MoreRows,
    )
    .await;
    tab.rig.close().await;
}
