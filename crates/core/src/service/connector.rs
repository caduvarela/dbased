use std::sync::Arc;

use async_trait::async_trait;
use dbased_commands::{ConnectionSettings, Endpoint, ServerEndpoint, ServerKind, TlsMode};
use secrecy::SecretString;

use crate::drivers::mysql::{MysqlConfig, MysqlDriver, TlsMode as MysqlTlsMode};
use crate::drivers::postgres::{PostgresConfig, PostgresDriver, TlsMode as PostgresTlsMode};
use crate::{CoreError, Driver, DriverFactory};

/// Builds a driver from stored settings. Injected so tests can script the database side.
/// `password` is `None` for a file endpoint and when the user gave none.
#[async_trait]
pub trait DriverConnector: Send + Sync {
    async fn connect(
        &self,
        settings: &ConnectionSettings,
        password: Option<SecretString>,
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
    ) -> Result<Arc<dyn Driver>, CoreError> {
        let server = match &settings.endpoint {
            Endpoint::Server(server) => server,
            // @TODO: the SQLite driver is step 3 of docs/PROJECT.md 12.13.
            Endpoint::File(_) => return Err(CoreError::NotImplemented("the SQLite driver")),
        };
        // @NOTE: a server may accept an empty password (trust authentication).
        let password = password.unwrap_or_else(|| SecretString::from(String::new()));
        let driver = match server.kind {
            ServerKind::Postgres => {
                PostgresDriver::connect(postgres_config(server, password)).await?
            }
            ServerKind::MySql => MysqlDriver::connect(mysql_config(server, password)).await?,
        };
        Ok(Arc::from(driver))
    }
}

fn postgres_config(server: &ServerEndpoint, password: SecretString) -> PostgresConfig {
    let mut config = PostgresConfig::new(
        server.host.clone(),
        server.port,
        server.user.clone(),
        password,
        server.database.clone(),
    );
    config.tls = match server.tls {
        TlsMode::Disable => PostgresTlsMode::Disable,
        TlsMode::Prefer => PostgresTlsMode::Prefer,
        TlsMode::Require => PostgresTlsMode::Require,
    };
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
    config.tls = match server.tls {
        TlsMode::Disable => MysqlTlsMode::Disable,
        TlsMode::Prefer => MysqlTlsMode::Prefer,
        TlsMode::Require => MysqlTlsMode::Require,
    };
    config
}
