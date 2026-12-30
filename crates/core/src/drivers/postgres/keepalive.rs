//! Asking the server to notice a client that vanished: a killed app, a cut network, a laptop that
//! never woke up (docs/PROJECT.md Part 31). It also keeps a firewall from forgetting the
//! connection. sqlx sets no socket option on this side.

use std::time::Duration;

use sqlx::PgConnection;

/// Unanswered questions before the server gives up: long enough for a short break of the network
/// not to cost the user's open transaction.
const QUESTIONS: u32 = 8;
/// How often a running statement looks whether its client is still there (Postgres 14).
const RUNNING_CHECK: &str = "10s";

// @NOTE: joined with `pg_settings`, so a server without one of them is not asked for it.
const SET_KEEPALIVE: &str = "SELECT set_config(s.name, w.value, false) FROM pg_settings s \
     JOIN (VALUES ('tcp_keepalives_idle', $1), ('tcp_keepalives_interval', $2), \
     ('tcp_keepalives_count', $3)) AS w(name, value) ON w.name = s.name";
const SET_RUNNING_CHECK: &str = "SELECT set_config(name, $1, false) FROM pg_settings \
     WHERE name = 'client_connection_check_interval'";

/// Set after the connect and not in its options, which a pooler such as PgBouncer refuses.
pub(super) async fn ask(
    connection: &mut PgConnection,
    keepalive: Option<Duration>,
) -> Result<(), sqlx::Error> {
    let Some(keepalive) = keepalive else {
        return Ok(());
    };
    let idle = keepalive.as_secs().max(1);
    let interval = (idle / 2).max(1);
    let set = sqlx::query(SET_KEEPALIVE)
        .bind(idle.to_string())
        .bind(interval.to_string())
        .bind(QUESTIONS.to_string())
        .execute(&mut *connection)
        .await;
    unless_refused(set.map(|_| ()))?;
    let set = sqlx::query(SET_RUNNING_CHECK)
        .bind(RUNNING_CHECK)
        .execute(connection)
        .await;
    unless_refused(set.map(|_| ()))
}

/// A server that cannot do it is used as it is.
fn unless_refused(set: Result<(), sqlx::Error>) -> Result<(), sqlx::Error> {
    match set {
        Err(sqlx::Error::Database(_)) => Ok(()),
        other => other,
    }
}
