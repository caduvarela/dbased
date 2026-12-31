#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! `FetchValue` and `SaveValue` of the large types over real Postgres and MySQL
//! (docs/PROJECT.md 23.10 V7).

mod support;

use dbased_commands::{
    Command, ConnectionSettings, Endpoint, Event, ExecuteTarget, PasswordSource, PasswordUpdate,
    ResultId, SaveSource, SaveTarget, ServerEndpoint, ServerKind, TabId, TlsMode, stored_bytes,
};
use secrecy::SecretString;
use support::rig::Rig;

const TAB: TabId = TabId(1);

async fn run(settings: ConnectionSettings, password: &str, script: &str) -> (Rig, ResultId) {
    let mut rig = Rig::start().await;
    let connection = rig.save(settings, PasswordUpdate::Keep).await;
    let password = PasswordSource::Typed(SecretString::from(password));
    rig.ask(|request| Command::Connect {
        request,
        id: connection,
        password,
        ssh_secret: PasswordSource::Saved,
    })
    .await;
    rig.send(Command::OpenTab {
        tab: TAB,
        connection,
    })
    .await;
    let events = rig
        .ask(|request| Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            tab: TAB,
            script: script.to_string(),
            target: ExecuteTarget::All,
            confirmed: false,
        })
        .await;
    let result = events.iter().find_map(|event| match event {
        Event::ResultFinished { result, .. } => Some(*result),
        _ => None,
    });
    (rig, result.expect("a finished result"))
}

/// Each column of the only row: what is fetched and what a save writes are `expected`, whole.
async fn check(rig: &mut Rig, result: ResultId, expected: &[&[u8]]) {
    let directory = tempfile::tempdir().unwrap();
    for (column, bytes) in expected.iter().enumerate() {
        let column = column as u32;
        let events = rig
            .ask(|request| Command::FetchValue {
                request,
                result,
                row: 0,
                column,
                limit: 1 << 20,
            })
            .await;
        let Some(Event::ValueLoaded { part, .. }) = events.last() else {
            panic!("column {column}: {events:?}");
        };
        let fetched = stored_bytes(&part.value).expect("a value");
        assert_eq!(fetched.as_ref(), *bytes, "column {column}");
        assert_eq!(part.total_bytes, bytes.len() as u64, "column {column}");

        let path = directory.path().join(format!("value-{column}"));
        let events = rig
            .ask(|request| Command::SaveValue {
                request,
                source: SaveSource::Cell {
                    result,
                    row: 0,
                    column,
                },
                target: SaveTarget::File(path.clone()),
            })
            .await;
        assert!(matches!(events.last(), Some(Event::ValueSaved { .. })));
        assert_eq!(std::fs::read(&path).unwrap(), *bytes, "column {column}");
    }
}

fn server(
    kind: ServerKind,
    port: u16,
    user: &str,
    database: &str,
    tls: TlsMode,
) -> ConnectionSettings {
    ConnectionSettings {
        name: "server".into(),
        endpoint: Endpoint::Server(ServerEndpoint {
            kind,
            host: "127.0.0.1".into(),
            port,
            user: user.into(),
            database: database.into(),
            tls,
            ca_file: None,
            ssh: None,
        }),
        environment: None,
        confirm_writes: false,
        transaction_mode: Default::default(),
        read_only: false,
    }
}

#[tokio::test]
async fn postgres_values_come_whole_as_stored() {
    let database = support::TestDatabase::create().await;
    let settings = server(
        ServerKind::Postgres,
        database.server.port,
        "postgres",
        &database.name,
        TlsMode::Disable,
    );
    let script = "SELECT '\\x00ff0102'::bytea, '{\"b\":1,\"a\":2}'::jsonb, '{ \"b\" : 1 }'::json, \
                  '<a b=\"c\">d</a>'::xml, repeat('x', 100000)";
    let (mut rig, result) = run(settings, support::PASSWORD, script).await;
    let long = "x".repeat(100_000);

    check(
        &mut rig,
        result,
        &[
            &[0, 255, 1, 2],
            br#"{"a": 2, "b": 1}"#,
            br#"{ "b" : 1 }"#,
            br#"<a b="c">d</a>"#,
            long.as_bytes(),
        ],
    )
    .await;
    rig.close().await;
}

#[tokio::test]
async fn mysql_values_come_whole_as_stored() {
    let database = support::mysql::TestDatabase::create().await;
    database
        .setup(&[
            "CREATE TABLE value_cells (binaries blob, packed varbinary(8), document json, \
             words longtext)",
            "INSERT INTO value_cells VALUES (X'00ff0102', X'6100', '{\"b\":1,\"a\":2}', \
             REPEAT('x', 100000))",
        ])
        .await;
    let settings = server(
        ServerKind::MySql,
        database.server.port,
        "root",
        &database.name,
        TlsMode::Require,
    );
    let (mut rig, result) = run(
        settings,
        support::mysql::PASSWORD,
        "SELECT * FROM value_cells",
    )
    .await;
    let long = "x".repeat(100_000);

    check(
        &mut rig,
        result,
        &[
            &[0, 255, 1, 2],
            b"a\0",
            br#"{"a": 2, "b": 1}"#,
            long.as_bytes(),
        ],
    )
    .await;
    rig.close().await;
}
