//! The exact count of a table tab (docs/PROJECT.md 26.2).

use sqlx::sqlite::{SqliteConnection, SqlitePool};
use sqlx::{Connection as _, Row as _, Sqlite};
use tokio_util::sync::CancellationToken;

use super::dialect::DIALECT;
use super::errors::map_sqlx_error;
use super::interrupt::Interrupt;
use crate::browse::{TableShape, count_template};
use crate::drivers::binding::query_builder;
use crate::drivers::session_support::run_stoppable;
use crate::{CoreError, SessionId};

pub(super) async fn count_table(
    pool: &SqlitePool,
    shape: &TableShape,
    stop: &CancellationToken,
) -> Result<Option<u64>, CoreError> {
    let mut pooled = pool.acquire().await.map_err(map_sqlx_error)?;
    let interrupt = Interrupt::default();
    interrupt
        .install(&mut pooled)
        .await
        .map_err(map_sqlx_error)?;
    // @NOTE: the connection now carries this count's interrupt, so it never goes back to the
    // pool.
    let mut connection = pooled.detach();
    let counted = count(&mut connection, shape, &interrupt, stop).await;
    connection.close_hard().await.ok();
    counted
}

async fn count(
    connection: &mut SqliteConnection,
    shape: &TableShape,
    interrupt: &Interrupt,
    stop: &CancellationToken,
) -> Result<Option<u64>, CoreError> {
    let template = count_template(&DIALECT, shape);
    let mut builder = query_builder::<Sqlite>(&template);
    let counting = builder.build().fetch_one(connection);
    // @NOTE: each connection has its own flag, so the id names nothing.
    let Some(counted) = run_stoppable(counting, stop, interrupt, SessionId(0)).await else {
        return Ok(None);
    };
    let rows: i64 = counted
        .and_then(|row| row.try_get(0))
        .map_err(map_sqlx_error)?;
    Ok(Some(u64::try_from(rows).unwrap_or_default()))
}
