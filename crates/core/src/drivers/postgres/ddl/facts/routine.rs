//! A function or procedure: the server writes its whole definition.

use sqlx::PgConnection;
use sqlx::postgres::types::Oid;

use super::super::super::details::column;
use super::super::super::errors::map_sqlx_error;
use super::super::defined;
use super::{Routine, access};
use crate::CoreError;

const ROUTINE_SQL: &str = "\
    SELECT pg_get_functiondef(p.oid) AS definition, p.oid::regprocedure::text AS signature, \
        obj_description(p.oid, 'pg_proc') AS comment \
    FROM pg_proc p WHERE p.oid = $1";

pub(in super::super) async fn routine(
    connection: &mut PgConnection,
    oid: Oid,
    procedure: bool,
) -> Result<Routine, CoreError> {
    let row = sqlx::query(ROUTINE_SQL)
        .bind(oid)
        .fetch_one(&mut *connection)
        .await
        .map_err(map_sqlx_error)?;
    let signature: String = column(&row, "signature")?;
    let kind = if procedure { "PROCEDURE" } else { "FUNCTION" };
    Ok(Routine {
        procedure,
        definition: defined(column(&row, "definition")?)?,
        comment: column(&row, "comment")?,
        access: access::routine(connection, oid, kind, &signature).await?,
        signature,
    })
}
