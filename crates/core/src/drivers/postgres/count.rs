//! The exact count of a table tab (docs/PROJECT.md 26.2).

use sqlx::postgres::PgPool;
use sqlx::{Postgres, Row as _};
use tokio_util::sync::CancellationToken;

use super::dialect::DIALECT;
use super::errors::map_sqlx_error;
use crate::browse::{TableShape, count_template};
use crate::drivers::binding::query_builder;
use crate::drivers::session_support::run_stoppable;
use crate::{Canceller, CoreError, SessionId};

pub(super) async fn count_table(
    pool: &PgPool,
    canceller: &dyn Canceller,
    shape: &TableShape,
    stop: &CancellationToken,
) -> Result<Option<u64>, CoreError> {
    let mut connection = pool.acquire().await.map_err(map_sqlx_error)?;
    let backend = sqlx::query_scalar::<Postgres, i32>("SELECT pg_backend_pid()")
        .fetch_one(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let session = SessionId(
        u64::try_from(backend).map_err(|_| CoreError::Protocol("negative backend pid".into()))?,
    );
    let template = count_template(&DIALECT, shape);
    let mut builder = query_builder::<Postgres>(&template);
    let counting = builder.build().fetch_one(&mut *connection);
    let Some(counted) = run_stoppable(counting, stop, canceller, session).await else {
        drop(connection.detach());
        return Ok(None);
    };
    let rows: i64 = counted
        .and_then(|row| row.try_get(0))
        .map_err(map_sqlx_error)?;
    Ok(Some(u64::try_from(rows).unwrap_or_default()))
}
