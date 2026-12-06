use std::sync::Arc;

use async_trait::async_trait;
use dbased_commands::{ConnectionSettings, DatabaseKind, TlsMode};
use secrecy::SecretString;

use crate::drivers::mysql::{MysqlConfig, MysqlDriver, TlsMode as MysqlTlsMode};
use crate::drivers::postgres::{PostgresConfig, PostgresDriver, TlsMode as PostgresTlsMode};
use crate::{CoreError, Driver, DriverFactory};

/// Builds a driver from stored settings. Injected so tests can script the database side.
#[async_trait]
pub trait DriverConnector: Send + Sync {
    async fn connect(
        &self,
        settings: &ConnectionSettings,
        password: SecretString,
    ) -> Result<Arc<dyn Driver>, CoreError>;
}

/// The production connector.
pub struct DefaultConnector;

#[async_trait]
impl DriverConnector for DefaultConnector {
    async fn connect(
        &self,
        settings: &ConnectionSettings,
        password: SecretString,
    ) -> Result<Arc<dyn Driver>, CoreError> {
        let driver = match settings.kind {
            DatabaseKind::Postgres => {
                PostgresDriver::connect(postgres_config(settings, password)).await?
            }
            DatabaseKind::MySql => MysqlDriver::connect(mysql_config(settings, password)).await?,
        };
        Ok(Arc::from(driver))
    }
}

fn postgres_config(settings: &ConnectionSettings, password: SecretString) -> PostgresConfig {
    let mut config = PostgresConfig::new(
        settings.host.clone(),
        settings.port,
        settings.user.clone(),
        password,
        settings.database.clone(),
    );
    config.tls = match settings.tls {
        TlsMode::Disable => PostgresTlsMode::Disable,
        TlsMode::Prefer => PostgresTlsMode::Prefer,
        TlsMode::Require => PostgresTlsMode::Require,
    };
    config
}

fn mysql_config(settings: &ConnectionSettings, password: SecretString) -> MysqlConfig {
    let mut config = MysqlConfig::new(
        settings.host.clone(),
        settings.port,
        settings.user.clone(),
        password,
        settings.database.clone(),
    );
    config.tls = match settings.tls {
        TlsMode::Disable => MysqlTlsMode::Disable,
        TlsMode::Prefer => MysqlTlsMode::Prefer,
        TlsMode::Require => MysqlTlsMode::Require,
    };
    config
}
