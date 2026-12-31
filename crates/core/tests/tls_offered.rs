#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! "Does not accept encryption" is said only of what answered so itself (docs/PROJECT.md 28.1,
//! Part 31): each server with TLS off and on, and PgBouncer in front of one.

mod support;

use dbased_commands::{
    Command, ConnectionSettings, Endpoint, ErrorKind, Event, PasswordSource, ServerKind, TlsMode,
};
use secrecy::SecretString;
use support::pooler::Release;
use support::portions::{Tab, server_settings};
use support::rig::Rig;
use support::{PASSWORD, TestDatabase, mysql};
use testcontainers::{ContainerAsync, GenericImage};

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

/// What the button does: a connect that was refused, the mode saved as "If possible" with the
/// password kept, and a connect again (docs/PROJECT.md 5.3).
async fn goes_on_without_encryption(settings: &ConnectionSettings, user_password: &str) {
    let mut tab = Tab::open(
        in_mode(settings.clone(), TlsMode::Prefer),
        Some(user_password),
        30,
    )
    .await;
    assert_eq!(tab.value("SELECT 41 + 1").await, 42);
    tab.rig.close().await;
}

/// The password is one the server has not cached, of the plugin MySQL uses by default.
#[tokio::test]
async fn mysql_without_tls_says_why_it_will_not_take_an_uncached_password() {
    let database = mysql::TestDatabase::create_without_tls().await;
    let mut admin = Tab::open(
        in_mode(
            server_settings(
                ServerKind::MySql,
                database.server.port,
                "root",
                &database.name,
            ),
            TlsMode::Disable,
        ),
        Some(PASSWORD),
        30,
    )
    .await;
    let user = format!("uncached_{}", database.server.port);
    admin
        .run(&format!(
            "CREATE USER '{user}'@'%' IDENTIFIED WITH caching_sha2_password BY '{PASSWORD}'"
        ))
        .await;
    admin
        .run(&format!(
            "GRANT SELECT ON `{}`.* TO '{user}'@'%'",
            database.name
        ))
        .await;
    let settings = server_settings(
        ServerKind::MySql,
        database.server.port,
        &user,
        &database.name,
    );

    let refused = refusal(&settings, TlsMode::Require).await;
    let next = refusal(&settings, TlsMode::Prefer).await;

    admin.run(&format!("DROP USER '{user}'@'%'")).await;
    admin.rig.close().await;
    assert_eq!(refused, Some(ErrorKind::TlsUnsupported));
    assert_eq!(next, Some(ErrorKind::Configuration));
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
            false => {
                assert_has_no_tls(&settings).await;
                goes_on_without_encryption(&settings, PASSWORD).await;
            }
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
            false => {
                assert_has_no_tls(&settings).await;
                goes_on_without_encryption(&settings, PASSWORD).await;
            }
        }
    }
}

async fn pooler(client_tls: &str) -> (ContainerAsync<GenericImage>, ConnectionSettings) {
    let (container, port) =
        support::pooler::start(Release::Current, &[("CLIENT_TLS", client_tls)]).await;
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
            false => TlsMode::Prefer,
        };
        let mut tab = Tab::open(in_mode(settings, tls), Some(PASSWORD), 30).await;
        assert_eq!(tab.value("SELECT 41 + 1").await, 42, "{client_tls}");
        tab.rig.close().await;
        container.rm().await.unwrap();
    }
}
