use dbased_commands::CoreSentence;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use dbased_commands::{
    ConnectionSettings, Endpoint, FileEndpoint, ServerEndpoint, ServerKind, SshLogin, SshTunnel,
};
use etcetera::home_dir;
use secrecy::SecretString;

use crate::drivers::carrier::{self, Carrier};
use crate::drivers::mysql::{MysqlConfig, MysqlDriver};
use crate::drivers::postgres::{PostgresConfig, PostgresDriver};
use crate::drivers::sqlite::{SqliteConfig, SqliteDriver};
use crate::ssh::{Login, ServerRequest, SshEnvironment, Tunnel, TunnelRequest};
use crate::{CoreError, Driver, DriverFactory};

#[cfg(test)]
mod tests;

/// How to open a connection, apart from where it leads.
#[derive(Debug, Clone)]
pub struct ConnectOptions {
    /// For the SSH server and for the database, each on its own.
    pub timeout: Duration,
    /// The password of the SSH user, or the passphrase of a key file.
    pub ssh_secret: Option<SecretString>,
    /// `None` sends no SSH keepalives.
    pub keepalive: Option<Duration>,
    /// DBased's own `known_hosts`.
    pub known_hosts: PathBuf,
    pub server: ServerCare,
}

/// What a server is spared from (docs/PROJECT.md Part 31).
#[derive(Debug, Clone, Copy, Default)]
pub struct ServerCare {
    /// How long an unused connection stays open; `None` keeps it.
    pub idle: Option<Duration>,
    /// When the server asks whether a silent client is still there; `None` never tells it to.
    pub keepalive: Option<Duration>,
}

/// Builds a driver from stored settings. Injected so tests can script the database side.
/// `password` is `None` for a file endpoint and when the user gave none.
#[async_trait]
pub trait DriverConnector: Send + Sync {
    async fn connect(
        &self,
        settings: &ConnectionSettings,
        password: Option<SecretString>,
        options: ConnectOptions,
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
        options: ConnectOptions,
    ) -> Result<Arc<dyn Driver>, CoreError> {
        let environment = system_environment(&options)?;
        connect_in(environment, settings, password, options).await
    }
}

fn system_environment(options: &ConnectOptions) -> Result<SshEnvironment, CoreError> {
    let home = home_dir().map_err(|error| {
        CoreError::Configuration(format!(
            "{}{error}",
            CoreSentence::NoHomeDirectory.english()
        ))
    })?;
    Ok(SshEnvironment::from_system(
        home,
        options.known_hosts.clone(),
        options.timeout,
        options.keepalive,
    ))
}

/// What `DefaultConnector` does, with `ssh`'s surroundings given: tests use their own.
pub async fn connect_in(
    environment: SshEnvironment,
    settings: &ConnectionSettings,
    password: Option<SecretString>,
    options: ConnectOptions,
) -> Result<Arc<dyn Driver>, CoreError> {
    let server = match &settings.endpoint {
        Endpoint::Server(server) => server,
        Endpoint::File(file) => {
            let config = sqlite_config(settings, file);
            return Ok(Arc::from(SqliteDriver::connect(config).await?));
        }
    };
    let Some(ssh) = &server.ssh else {
        return connect_server(settings, server, password, &options, None).await;
    };
    let secret = options.ssh_secret.clone();
    let request = tunnel_request(&environment, server, ssh, secret);
    let tunnel: Arc<dyn Carrier> = Arc::new(Tunnel::open(&environment, request).await?);
    let carried = Some(tunnel.clone());
    let connected = connect_server(settings, server, password, &options, carried.clone()).await;
    let connected = carrier::explain(&carried, connected);
    if connected.is_err() {
        tunnel.close().await;
    }
    connected
}

fn tunnel_request(
    environment: &SshEnvironment,
    server: &ServerEndpoint,
    ssh: &SshTunnel,
    secret: Option<SecretString>,
) -> TunnelRequest {
    let login = match &ssh.login {
        SshLogin::MyKeys => Login::MyKeys,
        SshLogin::KeyFile(path) => Login::KeyFile(in_home(path.clone(), &environment.home)),
        SshLogin::Password => Login::Password,
    };
    TunnelRequest {
        server: ServerRequest {
            name: ssh.host.trim().to_owned(),
            port: ssh.port,
            user: ssh.user.clone().filter(|user| !user.is_empty()),
        },
        login,
        secret,
        target_host: server.host.clone(),
        target_port: server.port,
    }
}

/// A `~` at the start of a key file's path is the home directory, as a shell would have it.
fn in_home(path: PathBuf, home: &std::path::Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) => home.join(rest),
        Err(_) => path,
    }
}

async fn connect_server(
    settings: &ConnectionSettings,
    server: &ServerEndpoint,
    password: Option<SecretString>,
    options: &ConnectOptions,
    carrier: Option<Arc<dyn Carrier>>,
) -> Result<Arc<dyn Driver>, CoreError> {
    // @NOTE: a server may accept an empty password (trust authentication).
    let password = password.unwrap_or_else(|| SecretString::from(String::new()));
    let driver = match server.kind {
        ServerKind::Postgres => {
            let mut config = postgres_config(server, password);
            config.connect_timeout = options.timeout;
            config.pool_idle = options.server.idle;
            config.server_keepalive = options.server.keepalive;
            config.carrier = carrier;
            config.read_only = settings.read_only;
            PostgresDriver::connect(config).await?
        }
        ServerKind::MySql => {
            let mut config = mysql_config(server, password);
            config.connect_timeout = options.timeout;
            config.pool_idle = options.server.idle;
            config.carrier = carrier;
            config.read_only = settings.read_only;
            MysqlDriver::connect(config).await?
        }
    };
    Ok(Arc::from(driver))
}

fn sqlite_config(settings: &ConnectionSettings, file: &FileEndpoint) -> SqliteConfig {
    let mut config = SqliteConfig::new(file.path.clone());
    config.read_only = settings.read_only;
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
    config.ca_file = server.ca_file.clone();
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
    config.ca_file = server.ca_file.clone();
    config
}
