#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! `INSERT` and JSON exports of a real MySQL (docs/PROJECT.md 25.2).

mod support;

use dbased_commands::{
    ConnectionSettings, Endpoint, Event, ExportFormat, ExportNote, ExportStatus, PasswordSource,
    ServerEndpoint, ServerKind, TlsMode,
};
use secrecy::SecretString;
use support::PASSWORD;
use support::copy::CopyTab;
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

fn notes(events: &[Event]) -> &[ExportNote] {
    match events.last() {
        Some(Event::ExportFinished {
            status: ExportStatus::Completed,
            notes,
            ..
        }) => notes,
        other => panic!("not completed: {other:?}"),
    }
}

#[tokio::test]
async fn an_exported_insert_runs_back_into_a_copy_of_the_table() {
    let database = TestDatabase::create().await;
    let mut tab = open(&database).await;
    let table = "(id int PRIMARY KEY, big bigint unsigned, exact decimal(30,10), words text, \
                 bytes varbinary(8), moment datetime(6), flag boolean, document json)";
    tab.execute(&format!(
        "CREATE TABLE source {table}; CREATE TABLE target {table}; \
         INSERT INTO source VALUES \
         (1, 18446744073709551615, 1.5, 'o''neil\\\\ \\n', X'00ff', '2026-12-26 10:00:00.5', \
          true, '{{\"a\": 1}}'), \
         (2, NULL, NULL, '', X'', NULL, NULL, NULL)"
    ))
    .await;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("rows.sql");
    let format = ExportFormat::SqlInsert {
        table: "source".into(),
    };

    let events = tab
        .export("SELECT * FROM source ORDER BY id", &path, format)
        .await;

    assert!(notes(&events).is_empty());
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.starts_with("-- literals assume"), "{written}");
    let retargeted = written.replace("INSERT INTO `source` ", "INSERT INTO `target` ");
    tab.execute(&retargeted).await;
    let (_, original) = tab.query("SELECT * FROM source ORDER BY id").await;
    let (_, copied) = tab.query("SELECT * FROM target ORDER BY id").await;
    assert_eq!(copied, original, "{written}");
    tab.close().await;
}

#[tokio::test]
async fn a_json_export_keeps_every_digit() {
    let database = TestDatabase::create().await;
    let mut tab = open(&database).await;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("rows.json");

    let query = "SELECT CAST(18446744073709551615 AS UNSIGNED) AS big, \
                 CAST('0.10' AS DECIMAL(10,2)) AS exact, NULL AS nothing";
    let events = tab.export(query, &path, ExportFormat::Json).await;

    assert!(notes(&events).is_empty());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[\n{\"big\": 18446744073709551615, \"exact\": 0.10, \"nothing\": null}\n]"
    );
    tab.close().await;
}
