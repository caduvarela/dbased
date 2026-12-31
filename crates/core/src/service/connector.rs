use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::{ConnectionSettings, Endpoint, FileEndpoint, ServerEndpoint, ServerKind};
use secrecy::SecretString;

use crate::drivers::mysql::{MysqlConfig, MysqlDriver};
use crate::drivers::postgres::{PostgresConfig, PostgresDriver};
use crate::drivers::sqlite::{SqliteConfig, SqliteDriver};
use crate::{CoreError, Driver, DriverFactory};

/// Builds a driver from stored settings. Injected so tests can script the database side.
/// `password` is `None` for a file endpoint and when the user gave none.
#[async_trait]
pub trait DriverConnector: Send + Sync {
    async fn connect(
        &self,
        settings: &ConnectionSettings,
        password: Option<SecretString>,
        timeout: Duration,
    ) -> Result<Arc<dyn Driver>, CoreError>;
}

/// The production connector.
pub struct DefaultConnector;

#[async_trait]
impl DriverConnector for DefaultConnector {
    async fn connect(
        &self,
        settings: &ConnectionSettings,
        password: Option<SecretString>,
        timeout: Duration,
    ) -> Result<Arc<dyn Driver>, CoreError> {
        let driver = match &settings.endpoint {
            Endpoint::Server(server) => connect_server(server, password, timeout).await?,
            Endpoint::File(file) => SqliteDriver::connect(sqlite_config(file)).await?,
        };
        Ok(Arc::from(driver))
    }
}

async fn connect_server(
    server: &ServerEndpoint,
    password: Option<SecretString>,
    timeout: Duration,
) -> Result<Box<dyn Driver>, CoreError> {
    // @NOTE: a server may accept an empty password (trust authentication).
    let password = password.unwrap_or_else(|| SecretString::from(String::new()));
    match server.kind {
        ServerKind::Postgres => {
            let mut config = postgres_config(server, password);
            config.connect_timeout = timeout;
            PostgresDriver::connect(config).await
        }
        ServerKind::MySql => {
            let mut config = mysql_config(server, password);
            config.connect_timeout = timeout;
            MysqlDriver::connect(config).await
        }
    }
}

fn sqlite_config(file: &FileEndpoint) -> SqliteConfig {
    let mut config = SqliteConfig::new(file.path.clone());
    config.read_only = file.read_only;
    config
}

fn postgres_config(server: &ServerEndpoint, password: SecretString) -> PostgresConfig {
    let mut config = PostgresConfig::new(
        server.host.clone(),
        server.port,
        server.user.clone(),
        password,
        server.database.clone(),
    );
    config.tls = server.tls;
    config
}

fn mysql_config(server: &ServerEndpoint, password: SecretString) -> MysqlConfig {
    let mut config = MysqlConfig::new(
        server.host.clone(),
        server.port,
        server.user.clone(),
        password,
        server.database.clone(),
    );
    config.tls = server.tls;
    config
}
