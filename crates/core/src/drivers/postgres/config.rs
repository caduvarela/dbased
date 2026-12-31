use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use dbased_commands::TlsMode;
use secrecy::SecretString;
use sqlx::postgres::{PgConnectOptions, PgSslMode};

use crate::SessionLimits;
use crate::drivers::carrier::Carrier;
use crate::drivers::session_support::CONNECT_TIMEOUT;
use crate::ssh::Endpoint;

use super::read_only;

#[derive(Debug, Clone)]
pub struct PostgresConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: SecretString,
    pub database: String,
    pub tls: TlsMode,
    /// Authorities trusted besides the system's, with `VerifyFull`.
    pub ca_file: Option<PathBuf>,
    /// The tunnel the connections go through; `host` stays the name the certificate is
    /// checked against.
    pub carrier: Option<Arc<dyn Carrier>>,
    /// How long a connection or a session may take to open.
    pub connect_timeout: Duration,
    pub limits: SessionLimits,
    /// How long to keep reading after a cancel before giving up on the session (3.2).
    pub drain_timeout: Duration,
    pub health_check_timeout: Duration,
    /// Short on purpose: a cancel must not queue behind busy pool users.
    pub cancel_acquire_timeout: Duration,
    pub pool_max_connections: u32,
    /// How long a pool connection may sit unused; `None` keeps it.
    pub pool_idle: Option<Duration>,
    /// Asks the server to notice a client that vanished; `None` leaves its own settings.
    pub server_keepalive: Option<Duration>,
    /// Every connection asks at its start to be refused writes (docs/PROJECT.md 32.3).
    pub read_only: bool,
}

impl PostgresConfig {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        user: impl Into<String>,
        password: SecretString,
        database: impl Into<String>,
    ) -> Self {
        Self {
            host: host.into(),
            port,
            user: user.into(),
            password,
            database: database.into(),
            tls: TlsMode::Require,
            ca_file: None,
            carrier: None,
            connect_timeout: CONNECT_TIMEOUT,
            limits: SessionLimits::default(),
            drain_timeout: Duration::from_secs(10),
            health_check_timeout: Duration::from_secs(5),
            cancel_acquire_timeout: Duration::from_secs(2),
            pool_max_connections: 5,
            pool_idle: Some(Duration::from_secs(5 * 60)),
            server_keepalive: Some(Duration::from_secs(60)),
            read_only: false,
        }
    }

    /// Typed builder only: the password never sits in a formatted URL (2.2).
    pub(super) fn connect_options(&self, authorities: Option<Vec<u8>>) -> PgConnectOptions {
        use secrecy::ExposeSecret;

        let options = PgConnectOptions::new_without_pgpass()
            .host(&self.host)
            .port(self.port)
            .username(&self.user)
            .password(self.password.expose_secret())
            .database(&self.database)
            .application_name("dbased")
            // @NOTE: PgBouncer refuses a connect that brings it; `EXACT_FLOATS` sets it after.
            .extra_float_digits(None)
            .ssl_mode(ssl_mode(self.tls));
        let options = self.through_carrier(options);
        let options = match self.read_only {
            true => read_only::ask(options),
            false => options,
        };
        match authorities {
            Some(authorities) => options.ssl_root_cert_from_pem(authorities),
            None => options,
        }
    }

    // @NOTE: `host` is left as it is: sqlx checks the certificate against it.
    fn through_carrier(&self, options: PgConnectOptions) -> PgConnectOptions {
        match self.carrier.as_ref().map(|carrier| carrier.endpoint()) {
            None => options,
            Some(Endpoint::Unix { directory, .. }) => options.socket(directory),
            Some(Endpoint::Loopback(address)) => {
                options.hostaddr(address.ip()).port(address.port())
            }
        }
    }
}

fn ssl_mode(mode: TlsMode) -> PgSslMode {
    match mode {
        TlsMode::Disable => PgSslMode::Disable,
        TlsMode::Prefer => PgSslMode::Prefer,
        TlsMode::Require => PgSslMode::Require,
        TlsMode::VerifyFull => PgSslMode::VerifyFull,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tls_defaults_to_require() {
        let config = PostgresConfig::new("h", 5432, "u", SecretString::from("p"), "d");
        assert!(matches!(
            config.connect_options(None).get_ssl_mode(),
            PgSslMode::Require
        ));
    }

    #[test]
    fn explicit_modes_are_mapped() {
        assert!(matches!(ssl_mode(TlsMode::Disable), PgSslMode::Disable));
        assert!(matches!(ssl_mode(TlsMode::Prefer), PgSslMode::Prefer));
    }

    #[test]
    fn debug_output_hides_the_password() {
        let config = PostgresConfig::new("h", 5432, "u", SecretString::from("hunter2"), "d");
        assert!(!format!("{config:?}").contains("hunter2"));
    }
}
