#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A normal connection changes no setting of a server connection that a pooler shares with other
//! programs (docs/PROJECT.md Part 31).

mod support;

use dbased_commands::{
    BrowseId, Command, ConnectionSettings, CsvOptions, Endpoint, ExportFormat, Parameters,
    ServerKind, TlsMode,
};
use sqlx::postgres::{PgConnectOptions, PgSslMode};
use sqlx::{Connection, PgConnection, Row};
use support::PASSWORD;
use support::pooler::Release;
use support::portions::{TAB, Tab, server_settings};

const TRANSACTION: (&str, &str) = ("POOL_MODE", "transaction");
/// One server connection, so that whatever stays on it reaches the next client.
const SHARED: (&str, &str) = ("POOL_SIZE", "1");
const DROPPED: (&str, &str) = ("IGNORE_PARAMETERS", "options,extra_float_digits");

/// Set by DBased or carried by an export: none of them may be left as a session's own.
const UNTOUCHED: &str = "SELECT name || '=' || setting || CASE source WHEN 'session' \
     THEN ' (set in the session)' ELSE '' END FROM pg_settings WHERE name IN \
     ('extra_float_digits', 'tcp_keepalives_idle', 'tcp_keepalives_interval', \
      'tcp_keepalives_count', 'client_connection_check_interval', 'search_path', \
      'default_transaction_read_only') ORDER BY name";
/// A pooler keeps these apart for each client, so only their values count.
const KEPT_APART: [&str; 3] = ["SHOW datestyle", "SHOW timezone", "SHOW role"];

/// A program that is not DBased, through the same pooler.
async fn other_client(port: u16) -> PgConnection {
    let options = PgConnectOptions::new_without_pgpass()
        .host("127.0.0.1")
        .port(port)
        .username("postgres")
        .password(PASSWORD)
        .database("postgres")
        .extra_float_digits(None)
        .ssl_mode(PgSslMode::Disable);
    PgConnection::connect_with(&options).await.unwrap()
}

async fn answers(client: &mut PgConnection) -> Vec<String> {
    let mut found = Vec::new();
    for question in [UNTOUCHED].into_iter().chain(KEPT_APART) {
        let rows = sqlx::raw_sql(question).fetch_all(&mut *client).await;
        for row in rows.unwrap() {
            found.push(row.try_get(0).unwrap());
        }
    }
    found
}

fn settings_of(port: u16) -> ConnectionSettings {
    let mut settings = server_settings(ServerKind::Postgres, port, "postgres", "postgres");
    if let Endpoint::Server(server) = &mut settings.endpoint {
        server.tls = TlsMode::Disable;
    }
    settings
}

/// Run, browse, count and export, the last one with what it takes over from the tab.
async fn use_everything(tab: &mut Tab) {
    tab.run("SELECT n, third FROM numbers").await;
    let connection = tab.connection;
    tab.rig.open_ok(1, connection, "public", "numbers").await;
    tab.rig.more_ok(1).await;
    let browse = BrowseId(1);
    tab.rig.send(Command::CloseBrowse { browse }).await;
    let count = support::count::statement(connection, None, "SELECT * FROM numbers");
    assert_eq!(tab.rig.count(count).await, 500);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("numbers.csv");
    let target = path.clone();
    tab.rig
        .ask(|request| Command::Export {
            request,
            connection,
            tab: Some(TAB),
            sql: "SELECT n, third FROM numbers".into(),
            path: target,
            format: ExportFormat::Csv(CsvOptions::default()),
            confirmed: false,
            parameters: Parameters::AsWritten,
        })
        .await;
    let written = std::fs::read_to_string(path).unwrap();
    assert_eq!(written.lines().count(), 501, "{written}");
}

async fn assert_nothing_is_left(release: Release, settings: &[(&str, &str)]) {
    let (container, port) = support::pooler::start(release, settings).await;
    let mut other = other_client(port).await;
    let create = "CREATE TABLE numbers AS SELECT n, n / 3.0::float8 AS third \
         FROM generate_series(1, 500) AS n; ALTER TABLE numbers ADD PRIMARY KEY (n)";
    sqlx::raw_sql(create).execute(&mut other).await.unwrap();
    sqlx::raw_sql("SET datestyle = 'German'")
        .execute(&mut other)
        .await
        .unwrap();
    let before = answers(&mut other).await;

    let mut tab = Tab::open(settings_of(port), Some(PASSWORD), 0).await;
    use_everything(&mut tab).await;

    assert_eq!(
        answers(&mut other).await,
        before,
        "{release:?} {settings:?}"
    );
    tab.rig.close().await;
    assert_eq!(
        answers(&mut other).await,
        before,
        "{release:?} {settings:?}"
    );
    let log = String::from_utf8(container.stderr_to_vec().await.unwrap()).unwrap();
    let refused = log
        .lines()
        .filter(|line| line.contains("closing because: unsupported startup parameter"))
        .count();
    // @NOTE: asked once: the later connections do not repeat what was refused.
    let dropped = settings.contains(&DROPPED);
    assert_eq!(refused, usize::from(!dropped), "{release:?}: {log}");
    container.rm().await.unwrap();
}

#[tokio::test]
async fn a_pooler_that_refuses_our_settings_has_none_of_them_set() {
    for release in [Release::Previous, Release::Current] {
        assert_nothing_is_left(release, &[TRANSACTION, SHARED]).await;
    }
}

#[tokio::test]
async fn a_pooler_that_drops_our_settings_has_none_of_them_set() {
    assert_nothing_is_left(Release::Previous, &[TRANSACTION, SHARED, DROPPED]).await;
}
