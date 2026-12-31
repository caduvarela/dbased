//! What every connection asks for as it starts (docs/PROJECT.md Part 31): every digit of a float,
//! and that the server notice a client that vanished (a killed app, a cut network, a laptop that
//! never woke up). Never with `SET`: behind a pooler that shares server connections, a `SET`
//! would change what other programs get.

use std::time::Duration;

use sqlx::Connection as _;
use sqlx::PgConnection;
use sqlx::error::DatabaseError;
use sqlx::postgres::PgConnectOptions;

use super::read_only;
use crate::CoreError;

/// Unanswered questions before the server gives up: long enough for a short break of the network
/// not to cost the user's open transaction.
const QUESTIONS: &str = "8";
/// How often a running statement looks whether its client is still there (Postgres 14).
const RUNNING_CHECK: &str = "10s";

type Parameter = (&'static str, String);

fn wanted(keepalive: Option<Duration>) -> Vec<Parameter> {
    // @NOTE: the server may be set to round what it shows.
    let mut parameters = vec![("extra_float_digits", "2".to_owned())];
    if let Some(keepalive) = keepalive {
        let idle = keepalive.as_secs().max(1);
        let interval = (idle / 2).max(1);
        parameters.extend([
            ("tcp_keepalives_idle", idle.to_string()),
            ("tcp_keepalives_interval", interval.to_string()),
            ("tcp_keepalives_count", QUESTIONS.to_owned()),
            ("client_connection_check_interval", RUNNING_CHECK.to_owned()),
        ]);
    }
    parameters
}

/// The first connection, with the options every later one of this driver is to use: what was
/// refused here is not asked for again, so only the first connection pays for a refusal.
pub(super) async fn connect(
    base: &PgConnectOptions,
    keepalive: Option<Duration>,
    read_only: bool,
) -> Result<(PgConnection, PgConnectOptions), CoreError> {
    let mut asked = wanted(keepalive);
    loop {
        let options = match asked.is_empty() {
            true => base.clone(),
            false => base.clone().options(asked.clone()),
        };
        let error = match PgConnection::connect_with(&options).await {
            Ok(connection) => return Ok((connection, options)),
            Err(error) => error,
        };
        if !drop_refused(&mut asked, &error) {
            return Err(read_only::connect_error(error, read_only));
        }
    }
}

/// Whether something was taken out of `asked`, so that another attempt is worth making.
fn drop_refused(asked: &mut Vec<Parameter>, error: &sqlx::Error) -> bool {
    let Some(error) = error.as_database_error() else {
        return false;
    };
    let before = asked.len();
    if read_only::is_pooler_refusal(error) {
        asked.clear();
    } else {
        asked.retain(|(name, _)| !is_about(error, name));
    }
    asked.len() < before
}

/// A server names what it will not take, in whatever language it answers.
fn is_about(error: &dyn DatabaseError, name: &str) -> bool {
    error.message().contains(name)
}

#[cfg(test)]
mod tests;
