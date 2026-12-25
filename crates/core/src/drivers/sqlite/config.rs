use std::path::PathBuf;
use std::time::Duration;

use sqlx::sqlite::SqliteConnectOptions;

use crate::SessionLimits;

/// A SQLite database is a file; there is nothing secret to hold (docs/PROJECT.md 12.2, 12.3).
#[derive(Debug, Clone)]
pub struct SqliteConfig {
    pub path: PathBuf,
    pub read_only: bool,
    pub limits: SessionLimits,
    /// How long a statement waits for another connection's lock (12.6).
    pub busy_timeout: Duration,
    /// How long to keep reading after a cancel before giving up on the session (3.2).
    /// Must exceed `busy_timeout`: a lock wait cannot be interrupted (12.4).
    pub drain_timeout: Duration,
    pub health_check_timeout: Duration,
    pub pool_max_connections: u32,
}

impl SqliteConfig {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            read_only: false,
            limits: SessionLimits::default(),
            busy_timeout: Duration::from_secs(5),
            drain_timeout: Duration::from_secs(10),
            health_check_timeout: Duration::from_secs(5),
            pool_max_connections: 2,
        }
    }

    /// DBased never changes the file on its own: no journal mode, no optimize, no creation (12.3).
    pub(super) fn connect_options(&self) -> SqliteConnectOptions {
        SqliteConnectOptions::new()
            .filename(&self.path)
            .read_only(self.read_only)
            .create_if_missing(false)
            .busy_timeout(self.busy_timeout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drain_always_outlasts_a_lock_wait() {
        let config = SqliteConfig::new("/tmp/database.db");
        assert!(config.busy_timeout < config.drain_timeout);
    }
}
