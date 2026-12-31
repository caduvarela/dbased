#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Read only is never set on a connection a pooler shares: it is asked for at the start, and
//! where that cannot be guaranteed there is no connection (docs/PROJECT.md 32.3).

mod support;

use dbased_commands::{
    Command, ConnectionSettings, CoreSentence, Endpoint, ErrorInfo, ErrorKind, Event,
    ExecuteTarget, PasswordSource, ServerKind, TlsMode,
};
use secrecy::SecretString;
use sqlx::postgres::{PgConnectOptions, PgSslMode};
use sqlx::{Connection, PgConnection, Row};
use support::PASSWORD;
use support::pooler::Release;
use support::portions::{TAB, Tab, server_settings};
use support::rig::Rig;

const DROPPED: (&str, &str) = ("IGNORE_PARAMETERS", "options,extra_float_digits");
const DROPPED_BY_NAME: (&str, &str) = ("IGNORE_PARAMETERS", "default_transaction_read_only");
const TRANSACTION: (&str, &str) = ("POOL_MODE", "transaction");
/// One server connection, so that whatever stays on it reaches the next client.
const SHARED: (&str, &str) = ("POOL_SIZE", "1");

fn read_only_settings(port: u16) -> ConnectionSettings {
    let mut settings = server_settings(ServerKind::Postgres, port, "postgres", "postgres");
    if let Endpoint::Server(server) = &mut settings.endpoint {
        server.tls = TlsMode::Disable;
    }
    settings.read_only = true;
    settings
}

/// What Test connection fails with, as the app sends it.
async fn test_connection(port: u16) -> Option<ErrorInfo> {
    let mut rig = Rig::start().await;
    let settings = read_only_settings(port);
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
        Some(Event::RequestFailed { error, .. }) => Some(error),
        _ => None,
    }
}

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

async fn read_only_setting(client: &mut PgConnection) -> String {
    let row = sqlx::raw_sql("SHOW default_transaction_read_only")
        .fetch_one(client)
        .await
        .unwrap();
    row.try_get(0).unwrap()
}

async fn assert_others_can_write(port: u16) {
    let mut client = other_client(port).await;
    assert_eq!(read_only_setting(&mut client).await, "off");
    let write = "CREATE TABLE written (id INTEGER); DROP TABLE written";
    sqlx::raw_sql(write).execute(&mut client).await.unwrap();
    client.close().await.unwrap();
}

async fn assert_no_connection(release: Release, settings: &[(&str, &str)]) {
    let (container, port) = support::pooler::start(release, settings).await;

    let failed = test_connection(port).await;

    let Some(error) = failed else {
        panic!("a read-only connection went through: {release:?} {settings:?}");
    };
    assert_eq!(error.kind, ErrorKind::Connection, "{error:?}");
    let sentence = CoreSentence::ReadOnlyPooler.english();
    assert!(error.message.contains(sentence), "{error:?}");
    assert_others_can_write(port).await;
    container.rm().await.unwrap();
}

#[tokio::test]
async fn a_pooler_that_refuses_the_parameter_gets_no_read_only_connection() {
    for settings in [&[SHARED][..], &[TRANSACTION, SHARED][..]] {
        assert_no_connection(Release::Previous, settings).await;
    }
}

/// The check after connecting: the parameter is accepted and then not applied.
#[tokio::test]
async fn a_pooler_that_drops_the_parameter_gets_no_read_only_connection() {
    for transaction in [false, true] {
        assert_no_connection(Release::Previous, &dropping(DROPPED, transaction)).await;
        // @NOTE: since 1.26 ignoring `options` no longer drops what it carries.
        assert_no_connection(Release::Current, &dropping(DROPPED_BY_NAME, transaction)).await;
    }
}

fn dropping(
    ignored: (&'static str, &'static str),
    transaction: bool,
) -> Vec<(&'static str, &'static str)> {
    let mut settings = vec![ignored, SHARED];
    if transaction {
        settings.push(TRANSACTION);
    }
    settings
}

/// PgBouncer 1.26 takes the parameter and sets it for this client alone.
#[tokio::test]
async fn a_pooler_that_keeps_read_only_per_client_leaves_the_others_writing() {
    for settings in [&[SHARED][..], &[DROPPED, SHARED][..]] {
        let (container, port) = support::pooler::start(Release::Current, settings).await;
        assert!(test_connection(port).await.is_none(), "{settings:?}");
        assert_others_can_write(port).await;
        container.rm().await.unwrap();
    }

    let settings = [TRANSACTION, SHARED];
    let (container, port) = support::pooler::start(Release::Current, &settings).await;
    let mut tab = Tab::open(read_only_settings(port), Some(PASSWORD), 0).await;
    for _ in 0..2 {
        assert_tab_refused(&mut tab).await;
        assert_others_can_write(port).await;
    }
    tab.rig.close().await;
    container.rm().await.unwrap();
}

async fn assert_tab_refused(tab: &mut Tab) {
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
}

/// What the refusal is for: through an older pooler a `SET` of one client reaches the next.
#[tokio::test]
async fn a_set_through_an_older_transaction_pooler_reaches_other_clients() {
    let settings = [TRANSACTION, SHARED];
    let (container, port) = support::pooler::start(Release::Previous, &settings).await;
    let mut first = other_client(port).await;
    sqlx::raw_sql("SET default_transaction_read_only = on")
        .execute(&mut first)
        .await
        .unwrap();

    let mut second = other_client(port).await;

    assert_eq!(read_only_setting(&mut second).await, "on");
    container.rm().await.unwrap();
}
