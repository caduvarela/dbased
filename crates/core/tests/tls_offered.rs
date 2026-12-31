#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! "Does not accept encryption" is said only of what answered so itself (docs/PROJECT.md 28.1,
//! Part 31): each server with TLS off and on, and PgBouncer in front of one.

mod support;

use dbased_commands::{
    Command, ConnectionSettings, Endpoint, ErrorKind, Event, ExecuteTarget, PasswordSource,
    ServerKind, TlsMode,
};
use secrecy::SecretString;
use support::portions::{TAB, Tab, server_settings};
use support::rig::Rig;
use support::{PASSWORD, TestDatabase, mysql};
use testcontainers::core::{IntoContainerPort, WaitFor};
use testcontainers::runners::{AsyncBuilder, AsyncRunner};
use testcontainers::{ContainerAsync, GenericBuildableImage, GenericImage, ImageExt};

const DOCKERFILE: &str = include_str!("fixtures/pgbouncer.Dockerfile");

fn in_mode(mut settings: ConnectionSettings, tls: TlsMode) -> ConnectionSettings {
    if let Endpoint::Server(server) = &mut settings.endpoint {
        server.tls = tls;
    }
    settings
}

/// `None` when the connection worked.
async fn refusal(settings: &ConnectionSettings, tls: TlsMode) -> Option<ErrorKind> {
    let mut rig = Rig::start().await;
    let settings = in_mode(settings.clone(), tls);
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
    match events.last() {
        Some(Event::RequestFailed { error, .. }) => {
            // Shown when the test fails.
            println!("{tls:?}: {}", error.message);
            Some(error.kind.clone())
        }
        _ => None,
    }
}

async fn assert_has_no_tls(settings: &ConnectionSettings) {
    for tls in [TlsMode::Require, TlsMode::VerifyFull] {
        let refused = refusal(settings, tls).await;
        assert_eq!(refused, Some(ErrorKind::TlsUnsupported), "{tls:?}");
    }
    for tls in [TlsMode::Disable, TlsMode::Prefer] {
        assert_eq!(refusal(settings, tls).await, None, "{tls:?}");
    }
}

/// The certificate is one nobody vouches for: that is what a check has to say.
async fn assert_has_tls(settings: &ConnectionSettings) {
    for tls in [TlsMode::Require, TlsMode::Prefer] {
        assert_eq!(refusal(settings, tls).await, None, "{tls:?}");
    }
    let refused = refusal(settings, TlsMode::VerifyFull).await;
    let about_the_certificate = matches!(
        refused,
        Some(ErrorKind::TlsUnknownAuthority | ErrorKind::TlsSelfSigned | ErrorKind::TlsWrongName)
    );
    assert!(about_the_certificate, "{refused:?}");
}

#[tokio::test]
async fn postgres_with_tls_off_and_on() {
    for tls in [false, true] {
        let database = match tls {
            true => TestDatabase::create_tls().await,
            false => TestDatabase::create().await,
        };
        let port = database.server.port;
        let settings = server_settings(ServerKind::Postgres, port, "postgres", &database.name);
        match tls {
            true => assert_has_tls(&settings).await,
            false => assert_has_no_tls(&settings).await,
        }
    }
}

#[tokio::test]
async fn mysql_with_tls_off_and_on() {
    for tls in [false, true] {
        let database = match tls {
            true => mysql::TestDatabase::create().await,
            false => mysql::TestDatabase::create_without_tls().await,
        };
        let port = database.server.port;
        let settings = server_settings(ServerKind::MySql, port, "root", &database.name);
        match tls {
            true => assert_has_tls(&settings).await,
            false => assert_has_no_tls(&settings).await,
        }
    }
}

async fn pooler(client_tls: &str) -> (ContainerAsync<GenericImage>, ConnectionSettings) {
    let image = GenericBuildableImage::new("dbased-test-pgbouncer", "1")
        .with_dockerfile_string(DOCKERFILE)
        .build_image()
        .await
        .unwrap();
    let container = image
        .with_exposed_port(6432.tcp())
        .with_wait_for(WaitFor::message_on_stderr("process up"))
        .with_env_var("POSTGRES_PASSWORD", PASSWORD)
        .with_env_var("CLIENT_TLS", client_tls)
        .start()
        .await
        .unwrap();
    let port = container.get_host_port_ipv4(6432.tcp()).await.unwrap();
    let settings = server_settings(ServerKind::Postgres, port, "postgres", "postgres");
    (container, settings)
}

#[tokio::test]
async fn pgbouncer_answers_for_itself_whatever_the_database_has() {
    for (client_tls, has_tls) in [("disable", false), ("prefer", true), ("require", true)] {
        let (container, settings) = pooler(client_tls).await;
        match has_tls {
            true => assert_has_tls(&settings).await,
            false => assert_has_no_tls(&settings).await,
        }
        let tls = match has_tls {
            true => TlsMode::Require,
            false => TlsMode::Disable,
        };
        let mut tab = Tab::open(in_mode(settings, tls), Some(PASSWORD), 30).await;
        assert_eq!(tab.value("SELECT 41 + 1").await, 42, "{client_tls}");
        tab.rig.close().await;
        container.rm().await.unwrap();
    }
}

/// PgBouncer refuses a connect that brings an unknown setting, so it is set afterwards.
#[tokio::test]
async fn a_read_only_connection_holds_through_pgbouncer() {
    let (container, settings) = pooler("disable").await;
    let mut settings = in_mode(settings, TlsMode::Disable);
    settings.read_only = true;
    let mut tab = Tab::open(settings, Some(PASSWORD), 30).await;
    assert_eq!(tab.value("SELECT 41 + 1").await, 42);

    let events = tab
        .rig
        .ask(|request| Command::Execute {
            parameters: dbased_commands::Parameters::AsWritten,
            request,
            tab: TAB,
            script: "CREATE TABLE never (id INTEGER)".into(),
            target: ExecuteTarget::All,
            confirmed: true,
        })
        .await;
    let refused = events.iter().any(|event| {
        matches!(event, Event::ResultFinished { outcome, .. }
            if outcome.error.as_ref().is_some_and(|error| error.sqlstate == "25006"))
    });
    assert!(refused, "{events:?}");
    tab.rig.close().await;
    container.rm().await.unwrap();
}
