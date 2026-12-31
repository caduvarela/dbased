use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use dbased_commands::TlsMode;
use secrecy::SecretString;
use sqlx::mysql::{MySqlConnectOptions, MySqlSslMode};

use crate::drivers::carrier::Carrier;
use crate::drivers::session_support::CONNECT_TIMEOUT;
use crate::ssh::Endpoint;
use crate::{CoreError, SessionLimits};

#[derive(Debug, Clone)]
pub struct MysqlConfig {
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
    /// Every connection asks the server to refuse writes (docs/PROJECT.md 32.3).
    pub read_only: bool,
}

impl MysqlConfig {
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
            read_only: false,
        }
    }

    /// Refuses `VerifyFull` through a loopback port for any other host: sqlx connects MySQL to
    /// the name it checks, so the name of the certificate could not be the server's.
    pub(super) fn check_carrier(&self) -> Result<(), CoreError> {
        let Some(carrier) = &self.carrier else {
            return Ok(());
        };
        let Endpoint::Loopback(address) = carrier.endpoint() else {
            return Ok(());
        };
        if self.tls != TlsMode::VerifyFull || self.host == address.ip().to_string() {
            return Ok(());
        }
        Err(CoreError::SshUnsupported(
            "a MySQL server cannot be Verified through a tunnel on this system; \
             set Encryption to Encrypted",
        ))
    }

    /// Typed builder only: the password never sits in a formatted URL (2.2).
    pub(super) fn connect_options(&self, authorities: Option<Vec<u8>>) -> MySqlConnectOptions {
        use secrecy::ExposeSecret;

        // @NOTE: sqlx rewrites `sql_mode` and `time_zone` on connect by default. A SQL client must
        // show what the server would do for the user, so both are left alone.
        let mut options = MySqlConnectOptions::new()
            .host(&self.host)
            .port(self.port)
            .username(&self.user)
            .password(self.password.expose_secret())
            .ssl_mode(ssl_mode(self.tls))
            .pipes_as_concat(false)
            .no_engine_substitution(false)
            .timezone(None);
        if let Some(authorities) = authorities {
            options = options.ssl_ca_from_pem(authorities);
        }
        options = match self.carrier.as_ref().map(|carrier| carrier.endpoint()) {
            None => options,
            Some(Endpoint::Unix { socket, .. }) => options.socket(socket),
            // @NOTE: `check_carrier` has made sure that no name is checked against this.
            Some(Endpoint::Loopback(address)) => {
                options.host(&address.ip().to_string()).port(address.port())
            }
        };
        // @NOTE: the database is optional in a connection; naming an empty one is not "none".
        if self.database.is_empty() {
            return options;
        }
        options.database(&self.database)
    }
}

fn ssl_mode(mode: TlsMode) -> MySqlSslMode {
    match mode {
        TlsMode::Disable => MySqlSslMode::Disabled,
        TlsMode::Prefer => MySqlSslMode::Preferred,
        TlsMode::Require => MySqlSslMode::Required,
        TlsMode::VerifyFull => MySqlSslMode::VerifyIdentity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tls_defaults_to_require() {
        let config = MysqlConfig::new("h", 3306, "u", SecretString::from("p"), "d");
        assert!(matches!(
            config.connect_options(None).get_ssl_mode(),
            MySqlSslMode::Required
        ));
    }

    #[test]
    fn explicit_modes_are_mapped() {
        assert!(matches!(ssl_mode(TlsMode::Disable), MySqlSslMode::Disabled));
        assert!(matches!(ssl_mode(TlsMode::Prefer), MySqlSslMode::Preferred));
    }

    #[test]
    fn debug_output_hides_the_password() {
        let config = MysqlConfig::new("h", 3306, "u", SecretString::from("hunter2"), "d");
        assert!(!format!("{config:?}").contains("hunter2"));
    }
}
