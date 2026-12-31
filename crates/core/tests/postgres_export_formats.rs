#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! `INSERT` and JSON exports of a real Postgres (docs/PROJECT.md 25.2).

mod support;

use dbased_commands::{
    ConnectionSettings, Endpoint, Event, ExportFormat, ExportNote, ExportStatus, PasswordSource,
    ServerEndpoint, ServerKind, TlsMode,
};
use secrecy::SecretString;
use support::copy::CopyTab;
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
    let table = "(id int GENERATED ALWAYS AS IDENTITY PRIMARY KEY, small int, exact numeric, \
                 words text, bytes bytea, zoned timestamptz, document json, \
                 doubled int GENERATED ALWAYS AS (small * 2) STORED)";
    tab.execute(&format!(
        "CREATE TABLE source {table}; CREATE TABLE target {table}; \
         INSERT INTO source (small, exact, words, bytes, zoned, document) VALUES \
         (1, 12345678901234567890.5, E'o''neil\\n\\\\', '\\x00ff', now(), E'{{\"a\":\\n1}}'), \
         (NULL, 'NaN', '', '', NULL, NULL)"
    ))
    .await;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("rows.sql");
    // @NOTE: the aliases must give way to the table's own names, as in a copy.
    let query = "SELECT id AS key, small, exact, words, bytes, zoned, document, doubled \
                 FROM source ORDER BY id";
    let result = tab.execute(query).await;
    assert_eq!(
        tab.source_table(result).await.as_deref(),
        Some("public.source")
    );

    let format = ExportFormat::SqlInsert {
        table: "public.source".into(),
    };
    let events = tab.export(query, &path, format).await;

    assert_eq!(notes(&events), [ExportNote::GeneratedLeftOut(1)]);
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("OVERRIDING SYSTEM VALUE"), "{written}");
    let retargeted = written.replace(
        "INSERT INTO \"public\".\"source\" ",
        "INSERT INTO \"public\".\"target\" ",
    );
    tab.execute(&retargeted).await;
    let columns = "id, small, exact, words, bytes, zoned, document::text, doubled";
    let (_, original) = tab
        .query(&format!("SELECT {columns} FROM source ORDER BY id"))
        .await;
    let (_, copied) = tab
        .query(&format!("SELECT {columns} FROM target ORDER BY id"))
        .await;
    assert_eq!(copied, original, "{written}");
    tab.close().await;
}

#[tokio::test]
async fn json_lines_keep_digits_and_one_object_a_line() {
    let database = TestDatabase::create().await;
    let mut tab = open(&database).await;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("rows.jsonl");

    let query = "SELECT 9223372036854775807::int8 AS big, 0.10::numeric AS exact, true AS flag, \
                 E'[1,\\n2]'::json AS document, NULL::text AS nothing";
    let events = tab.export(query, &path, ExportFormat::JsonLines).await;

    assert!(notes(&events).is_empty());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{\"big\": 9223372036854775807, \"exact\": 0.10, \"flag\": true, \
         \"document\": [1, 2], \"nothing\": null}\n"
    );
    tab.close().await;
}
