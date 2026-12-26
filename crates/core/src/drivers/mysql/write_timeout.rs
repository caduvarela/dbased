//! MySQL drops a client that does not read for `net_write_timeout` (60 s by default), so our
//! own sessions raise theirs above the time a statement may stay paused (26.1).

use std::time::Duration;

use sqlx::MySqlConnection;

/// Left above the pause, for the statement to be ended once the pause is over.
const MARGIN: Duration = Duration::from_secs(30);

// @NOTE: assigned only when higher than what the session has, so a longer one of the user's
// server stays.
const RAISE: &str = "SET SESSION net_write_timeout = \
     GREATEST(@@SESSION.net_write_timeout, CAST(? AS UNSIGNED))";

/// What a session has to be raised to; `None` when it already is.
pub(super) fn needed(pause: Duration, raised: Duration) -> Option<Duration> {
    let needed = pause.saturating_add(MARGIN);
    (needed > raised).then_some(needed)
}

pub(super) async fn raise(
    connection: &mut MySqlConnection,
    seconds: Duration,
) -> Result<(), sqlx::Error> {
    sqlx::query(RAISE)
        .bind(seconds.as_secs())
        .execute(connection)
        .await
        .map(drop)
}
