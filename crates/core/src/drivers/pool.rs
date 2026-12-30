//! How the pool of a server treats connections nobody uses (docs/PROJECT.md Part 31).

use std::time::Duration;

use sqlx::pool::PoolOptions;
use sqlx::{Connection as _, Database, Pool};
use tokio::time::timeout;

/// How long an unused connection may take to answer before a new one replaces it. The pool's own
/// test has no limit, so a network that went silent would use up the whole wait for a connection.
const TEST_TIMEOUT: Duration = Duration::from_secs(2);

/// The most a pool may take to say goodbye. A network that went silent answers nothing, and
/// quitting the app waits for this.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(10);

/// Closes every connection. Those that do not answer in time are dropped.
pub(super) async fn close<DB: Database>(pool: &Pool<DB>) {
    timeout(CLOSE_TIMEOUT, pool.close()).await.ok();
}

/// Closes a connection unused for `idle`, and tests one before it is used again.
pub(super) fn release_idle<DB: Database>(
    options: PoolOptions<DB>,
    idle: Option<Duration>,
) -> PoolOptions<DB> {
    options
        .idle_timeout(idle)
        .test_before_acquire(false)
        .before_acquire(|connection, _| {
            Box::pin(async move {
                match timeout(TEST_TIMEOUT, connection.ping()).await {
                    Ok(answer) => answer.map(|()| true),
                    // @NOTE: an error drops the socket; a polite goodbye could hang too.
                    Err(_) => Err(sqlx::Error::PoolTimedOut),
                }
            })
        })
}
