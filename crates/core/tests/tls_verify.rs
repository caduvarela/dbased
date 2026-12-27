#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Each row of docs/PROJECT.md 28.1 against real Postgres and MySQL, asked through the Core
//! the way "Test connection" asks.

#[path = "support/certificates.rs"]
mod certificates;
// @NOTE: shared with other test binaries, which use the rest of it.
#[allow(dead_code)]
#[path = "support/rig.rs"]
mod rig;

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use certificates::{DATABASES, Database, PASSWORD, Server, server};
use dbased_commands::{
    Command, ConnectionSettings, Endpoint, ErrorInfo, ErrorKind, Event, IdentityProblem,
    PasswordSource, PasswordUpdate, ServerEndpoint, ServerKind, TlsMode,
};
use rig::Rig;
use secrecy::SecretString;

fn settings(server: &Server, tls: TlsMode, ca_file: Option<PathBuf>) -> ConnectionSettings {
    let (kind, user, database) = match server.database {
        Database::Postgres => (ServerKind::Postgres, "postgres", "postgres"),
        Database::MySql => (ServerKind::MySql, "root", "mysql"),
    };
    let endpoint = ServerEndpoint {
        kind,
        host: "127.0.0.1".into(),
        port: server.port,
        user: user.into(),
        database: database.into(),
        tls,
        ca_file,
        ssh: None,
    };
    ConnectionSettings::new("verified", Endpoint::Server(endpoint))
}

/// `None` when the connection worked.
async fn test(settings: ConnectionSettings) -> Option<ErrorInfo> {
    let mut rig = Rig::start().await;
    let events = rig
        .ask(|request| Command::TestConnection {
            request,
            id: None,
            settings,
            password: PasswordSource::Typed(SecretString::from(PASSWORD)),
            ssh_secret: PasswordSource::None,
        })
        .await;
    rig.close().await;
    match events.into_iter().last() {
        Some(Event::RequestCompleted { .. }) => None,
        Some(Event::RequestFailed { error, .. }) => Some(error),
        other => panic!("unexpected event: {other:?}"),
    }
}

struct Certificate {
    names: Vec<String>,
    valid_from: Option<SystemTime>,
    valid_until: Option<SystemTime>,
}

/// Connects verified, expects `kind`, and checks that the retry the dialog offers works.
async fn refused(server: &Server, ca_file: Option<PathBuf>, kind: ErrorKind) -> Certificate {
    let database = server.database;
    let error = test(settings(server, TlsMode::VerifyFull, ca_file))
        .await
        .unwrap_or_else(|| panic!("{database:?}: the certificate was accepted"));
    assert_eq!(error.kind, kind, "{database:?}: {}", error.message);
    let retry = test(settings(server, TlsMode::Require, None)).await;
    assert_eq!(retry, None, "{database:?}: the unchecked retry");
    match error.identity.map(|identity| *identity) {
        Some(IdentityProblem::Certificate {
            names,
            valid_from,
            valid_until,
        }) => Certificate {
            names,
            valid_from,
            valid_until,
        },
        other => panic!("{database:?}: no certificate problem: {other:?}"),
    }
}

fn year(start_of: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(start_of)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_right_certificate_and_file_connect() {
    for database in DATABASES {
        let server = server(database);
        let _shown = server.show("good").await;

        let file = Some(server.authority_file());
        let verified = test(settings(&server, TlsMode::VerifyFull, file)).await;

        assert_eq!(verified, None, "{database:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_authority_is_told() {
    for database in DATABASES {
        let server = server(database);
        let _shown = server.show("good").await;

        refused(&server, None, ErrorKind::TlsUnknownAuthority).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_name_is_told_with_the_names() {
    for database in DATABASES {
        let server = server(database);
        let _shown = server.show("wrong-name").await;

        let file = Some(server.authority_file());
        let shown = refused(&server, file, ErrorKind::TlsWrongName).await;

        assert_eq!(
            shown.names,
            ["db.internal", "other.internal"],
            "{database:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_that_names_no_server_is_told() {
    for database in DATABASES {
        let server = server(database);
        let _shown = server.show("no-name").await;

        let file = Some(server.authority_file());
        let shown = refused(&server, file, ErrorKind::TlsWrongName).await;

        assert!(shown.names.is_empty(), "{database:?}: {:?}", shown.names);
    }
}

// @NOTE: MySQL 8.4 refuses to load such a certificate (3888), so the next two rows are asked of
// it in `tls_impostor.rs` only.
#[tokio::test(flavor = "multi_thread")]
async fn an_expired_certificate_is_told_with_its_date() {
    let database = Database::Postgres;
    let server = server(database);
    let _shown = server.show("expired").await;

    let file = Some(server.authority_file());
    let shown = refused(&server, file, ErrorKind::TlsExpired).await;

    assert_eq!(shown.valid_until, Some(year(1_609_459_200)), "{database:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_not_valid_yet_is_told_with_its_date() {
    let database = Database::Postgres;
    let server = server(database);
    let _shown = server.show("not-yet-valid").await;

    let file = Some(server.authority_file());
    let shown = refused(&server, file, ErrorKind::TlsExpired).await;

    assert_eq!(shown.valid_from, Some(year(4_102_444_800)), "{database:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_self_signed_authority_is_told_with_and_without_its_file() {
    for database in DATABASES {
        let server = server(database);
        let _shown = server.show("self-signed").await;

        for file in [None, Some(server.self_signed_file())] {
            refused(&server, file, ErrorKind::TlsSelfSigned).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_file_without_a_certificate_is_refused() {
    for database in DATABASES {
        let server = server(database);
        let _shown = server.show("good").await;
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("authority.pem");
        std::fs::write(&file, "not a certificate").unwrap();

        let error = test(settings(&server, TlsMode::VerifyFull, Some(file)))
            .await
            .expect("refused");

        assert_eq!(error.kind, ErrorKind::Configuration, "{database:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_verified_connection_connects() {
    for database in DATABASES {
        let server = server(database);
        let _shown = server.show("good").await;
        let file = Some(server.authority_file());
        let mut rig = Rig::start().await;
        let password = PasswordUpdate::Save(SecretString::from(PASSWORD));
        let id = rig
            .save(settings(&server, TlsMode::VerifyFull, file), password)
            .await;

        let events = rig
            .ask(|request| Command::Connect {
                request,
                id,
                password: PasswordSource::Saved,
                ssh_secret: PasswordSource::Saved,
            })
            .await;

        assert!(
            matches!(events.last(), Some(Event::RequestCompleted { .. })),
            "{database:?}: {events:?}"
        );
        rig.close().await;
    }
}
