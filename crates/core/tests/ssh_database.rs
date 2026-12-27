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
#[path = "support/ssh_database.rs"]
mod ssh_database;
#[path = "support/ssh_flows.rs"]
mod ssh_flows;

use std::sync::Arc;

use certificates::{DATABASES, Database, PASSWORD, Server, server};
use dbased_commands::{
    Command, ConnectionSettings, Endpoint, ErrorInfo, ErrorKind, Event, IdentityProblem,
    PasswordSource, TlsMode,
};
use rig::Rig;
use secrecy::SecretString;
use ssh::server::{Rules, TestServer};
use ssh::{Isolated, completed, save, shown_key};
use ssh_database::{Admin, open, settings};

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

#[tokio::test(flavor = "multi_thread")]
async fn one_tunnel_serves_metadata_a_paused_result_an_export_a_count_and_a_cancel() {
    for kind in DATABASES {
        let database = server(kind);
        let _shown = database.show("good").await;
        let mut service = open(&database).await;
        ssh_flows::everything(&mut service.rig, service.id, &database).await;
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
