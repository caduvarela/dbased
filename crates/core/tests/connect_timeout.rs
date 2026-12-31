#![allow(clippy::unwrap_used)]

//! A server that never answers ends the attempt instead of holding it for ever.

use std::net::TcpListener;
use std::time::Duration;

use dbased_commands::TlsMode;
use dbased_core::drivers::mysql::{MysqlConfig, MysqlDriver};
use dbased_core::drivers::postgres::{PostgresConfig, PostgresDriver};
use dbased_core::{CoreError, DriverFactory as _};
use secrecy::SecretString;

const PATIENCE: Duration = Duration::from_secs(30);

/// Takes connections and says nothing: the system accepts them while nobody reads.
fn silent_server() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

#[tokio::test]
async fn connecting_to_a_silent_postgres_times_out() {
    let (_listener, port) = silent_server();
    let password = SecretString::from("unused");
    let mut config = PostgresConfig::new("127.0.0.1", port, "user", password, "database");
    config.tls = TlsMode::Disable;
    config.connect_timeout = Duration::from_millis(500);

    let connected = tokio::time::timeout(PATIENCE, PostgresDriver::connect(config))
        .await
        .expect("the attempt ends by itself");

    assert!(matches!(connected, Err(CoreError::ConnectTimeout(_))));
}

#[tokio::test]
async fn connecting_to_a_silent_mysql_times_out() {
    let (_listener, port) = silent_server();
    let password = SecretString::from("unused");
    let mut config = MysqlConfig::new("127.0.0.1", port, "user", password, "database");
    config.tls = TlsMode::Disable;
    config.connect_timeout = Duration::from_millis(500);

    let connected = tokio::time::timeout(PATIENCE, MysqlDriver::connect(config))
        .await
        .expect("the attempt ends by itself");

    assert!(matches!(connected, Err(CoreError::ConnectTimeout(_))));
}
