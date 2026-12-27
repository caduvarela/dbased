#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Real Postgres and MySQL behind the SSH server of the test: certificates are checked
//! against the database's own name, and everything a connection does goes through one tunnel.

// @NOTE: shared with other test binaries, which use the rest of them.
#[allow(dead_code)]
#[path = "support/certificates.rs"]
mod certificates;
#[allow(dead_code)]
#[path = "support/rig.rs"]
mod rig;
#[path = "support/ssh.rs"]
mod ssh;
#[allow(dead_code)]
#[path = "support/ssh_database.rs"]
mod ssh_database;

use std::sync::Arc;

use certificates::{DATABASES, Database, PASSWORD, Server, server};
use dbased_commands::{
    Command, ConnectionSettings, CountTarget, CsvOptions, Endpoint, ErrorInfo, ErrorKind, Event,
    ExecutionStatus, ExportFormat, ExportStatus, IdentityProblem, MetadataNode, PasswordSource,
    ResultStatus, TabId, TlsMode,
};
use rig::Rig;
use secrecy::SecretString;
use ssh::server::{Rules, TestServer};
use ssh::{Isolated, completed, save, shown_key};
use ssh_database::{Admin, execute, open, open_tab, run, settings};

/// A name only the SSH server knows, which the `wrong-name` certificate is for.
const INSIDE: &str = "db.internal";

async fn test(rig: &mut Rig, settings: ConnectionSettings) -> Option<ErrorInfo> {
    let events = rig
        .ask(|request| Command::TestConnection {
            request,
            id: None,
            settings,
            password: PasswordSource::Typed(SecretString::from(PASSWORD)),
            ssh_secret: PasswordSource::Typed(SecretString::from(ssh::PASSWORD)),
        })
        .await;
    match events.last() {
        Some(Event::RequestCompleted { .. }) => None,
        Some(Event::RequestFailed { error, .. }) => Some(error.clone()),
        other => panic!("{other:?}"),
    }
}

fn verified(database: &Server, ssh: &TestServer, host: &str) -> ConnectionSettings {
    let mut settings = settings(database, ssh.port, host, TlsMode::VerifyFull);
    if let Endpoint::Server(endpoint) = &mut settings.endpoint {
        endpoint.ca_file = Some(database.authority_file());
    }
    settings
}

fn names(error: &ErrorInfo) -> Vec<String> {
    match error.identity.as_deref() {
        Some(IdentityProblem::Certificate { names, .. }) => names.clone(),
        other => panic!("{other:?}: {}", error.message),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_certificate_is_checked_against_the_host_as_the_ssh_server_sees_it() {
    for kind in DATABASES {
        let database = server(kind);
        let rules = Rules {
            aliases: vec![(INSIDE, "127.0.0.1")],
            ..Rules::default()
        };
        let ssh = TestServer::start(rules).await;
        let mut rig = Rig::start_with(Arc::new(Isolated::new())).await;
        let asked = test(&mut rig, verified(&database, &ssh, INSIDE)).await;
        let (key, _) = shown_key(&[Event::RequestFailed {
            request: dbased_commands::RequestId(0),
            error: asked.expect("the key is asked about"),
        }]);
        let trusted = rig
            .ask(|request| Command::TrustHostKey { request, key })
            .await;
        assert!(completed(&trusted));

        {
            let _shown = database.show("wrong-name").await;
            let outcome = test(&mut rig, verified(&database, &ssh, INSIDE)).await;
            assert_eq!(outcome, None, "{kind:?}");
            let outcome = test(&mut rig, verified(&database, &ssh, "127.0.0.1")).await;
            let error = outcome.expect("the certificate does not name the address");
            assert_eq!(error.kind, ErrorKind::TlsWrongName, "{kind:?}");
        }
        let _shown = database.show("good").await;
        let outcome = test(&mut rig, verified(&database, &ssh, INSIDE)).await;
        let error = outcome.expect("the certificate names only the address");
        assert_eq!(error.kind, ErrorKind::TlsWrongName, "{kind:?}");
        assert_eq!(names(&error), ["127.0.0.1"], "{kind:?}");
        rig.close().await;
    }
}

/// Statements for each server: many rows, a long sleep with the word that finds it.
fn statements(kind: Database) -> (&'static str, &'static str, &'static str) {
    match kind {
        Database::Postgres => (
            "SELECT * FROM generate_series(1, 200000)",
            "SELECT pg_sleep(600)",
            "pg_sleep",
        ),
        Database::MySql => (
            "SELECT a.ORDINAL_POSITION FROM information_schema.columns a, \
             information_schema.columns b LIMIT 200000",
            "SELECT SLEEP(600)",
            "SLEEP(600)",
        ),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_tunnel_serves_metadata_a_paused_result_an_export_a_count_and_a_cancel() {
    const PAUSED: TabId = TabId(1);
    const CANCELLED: TabId = TabId(2);
    for kind in DATABASES {
        let database = server(kind);
        let _shown = database.show("good").await;
        if kind == Database::MySql {
            let mut admin = Admin::open(&database).await;
            // @NOTE: the system's own databases are not listed.
            admin.run("CREATE DATABASE IF NOT EXISTS shop").await;
        }
        let mut service = open(&database).await;
        let id = service.id;
        let rig = &mut service.rig;
        let (many, sleep, marker) = statements(kind);

        let children = rig
            .ask(|request| Command::LoadChildren {
                request,
                connection: id,
                node: MetadataNode::Connection,
            })
            .await;
        assert!(
            matches!(children.last(), Some(Event::ChildrenLoaded { items, .. }) if !items.is_empty()),
            "{kind:?}: {children:?}"
        );

        open_tab(rig, PAUSED, id).await;
        open_tab(rig, CANCELLED, id).await;
        rig.send(Command::SetPortionRows {
            tab: PAUSED,
            rows: Some(100),
        })
        .await;
        let paused = run(rig, PAUSED, many).await;
        assert!(
            paused.iter().any(
                |event| matches!(event, Event::ResultFinished { outcome, .. }
                if outcome.status == ResultStatus::Paused)
            ),
            "{kind:?}: {paused:?}"
        );

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("rows.csv");
        let exported = rig
            .ask(|request| Command::Export {
                request,
                connection: id,
                tab: None,
                sql: many.into(),
                path: path.clone(),
                format: ExportFormat::Csv(CsvOptions::default()),
                confirmed: true,
            })
            .await;
        assert!(
            matches!(exported.last(), Some(Event::ExportFinished { status, rows_written, .. })
                if *status == ExportStatus::Completed && *rows_written == 200_000),
            "{kind:?}: {:?}",
            exported.last()
        );

        let counted = rig
            .ask(|request| Command::CountRows {
                request,
                target: CountTarget::Statement {
                    connection: id,
                    tab: None,
                    sql: many.into(),
                },
            })
            .await;
        assert!(
            matches!(counted.last(), Some(Event::RowsCounted { .. })),
            "{kind:?}: {counted:?}"
        );

        let request = rig.request_id();
        rig.send(execute(request, CANCELLED, sleep)).await;
        Admin::open(&database).await.wait_for_running(marker).await;
        rig.send(Command::Cancel {
            tab: CANCELLED,
            request,
        })
        .await;
        let cancelled = rig.until_terminal(request).await;
        assert!(
            matches!(
                cancelled.last(),
                Some(Event::ExecutionFinished {
                    status: ExecutionStatus::Cancelled { .. },
                    ..
                })
            ),
            "{kind:?}: {cancelled:?}"
        );
        let disconnected = rig.ask(|request| Command::Disconnect { request, id }).await;
        assert!(completed(&disconnected), "{kind:?}: {disconnected:?}");
        service.rig.close().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mysql_without_encryption_says_to_encrypt_for_an_uncached_password() {
    let database = server(Database::MySql);
    let mut admin = Admin::open(&database).await;
    admin.run("DROP USER IF EXISTS 'uncached'@'%'").await;
    admin
        .run(&format!(
            "CREATE USER 'uncached'@'%' IDENTIFIED BY '{PASSWORD}'"
        ))
        .await;
    let ssh = TestServer::start(Rules::default()).await;
    let mut rig = Rig::start_with(Arc::new(Isolated::new())).await;
    let mut settings = settings(&database, ssh.port, "127.0.0.1", TlsMode::Disable);
    if let Endpoint::Server(endpoint) = &mut settings.endpoint {
        endpoint.user = "uncached".into();
        endpoint.database = String::new();
    }
    let id = save(&mut rig, settings.clone(), PASSWORD).await;
    let asked = ssh::connect(&mut rig, id).await;
    let (key, _) = shown_key(&asked);
    rig.ask(|request| Command::TrustHostKey { request, key })
        .await;

    let error = test(&mut rig, settings.clone()).await.expect("refused");

    assert_eq!(error.kind, ErrorKind::Configuration, "{}", error.message);
    assert!(error.message.contains("Encrypted"), "{}", error.message);
    if let Endpoint::Server(endpoint) = &mut settings.endpoint {
        endpoint.tls = TlsMode::Require;
    }
    assert_eq!(test(&mut rig, settings).await, None);
    rig.close().await;
}
