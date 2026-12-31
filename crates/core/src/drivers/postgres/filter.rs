//! Postgres decides whether it can read a filter value (docs/PROJECT.md 33.1): every value is
//! cast to its column's type and compared once before the table is read.

use sqlx::postgres::PgPool;
use sqlx::{Postgres, QueryBuilder};

use super::dialect::DIALECT;
use super::errors::map_sqlx_error;
use crate::CoreError;
use crate::browse::{EditDialect as _, TableShape, Template};
use crate::drivers::binding::query_builder;

pub(super) async fn check(pool: &PgPool, shape: &TableShape) -> Result<(), CoreError> {
    let template = comparisons(shape);
    let mut builder: QueryBuilder<Postgres> = query_builder(&template);
    match builder.build().execute(pool).await {
        Ok(_) => Ok(()),
        // @NOTE: the server's message quotes the value, so it is not passed on.
        Err(sqlx::Error::Database(error)) if refuses_value(error.code().as_deref()) => {
            Err(CoreError::InvalidFilter)
        }
        Err(error) => Err(map_sqlx_error(error)),
    }
}

/// `SELECT CAST($1 AS t) = CAST($2 AS t), ...`, which also finds a type without `=`.
fn comparisons(shape: &TableShape) -> Template {
    let mut out = Template::default();
    out.sql("SELECT ");
    let mut separator = "";
    for term in &shape.filter {
        let Some(column) = shape.columns.get(term.column as usize) else {
            continue;
        };
        out.sql(separator);
        DIALECT.key_operand(&mut out, column, &term.value);
        out.sql(" = ");
        DIALECT.key_operand(&mut out, column, &term.value);
        separator = ", ";
    }
    out
}

/// Data exceptions, and no `=` for the type.
fn refuses_value(sqlstate: Option<&str>) -> bool {
    sqlstate.is_some_and(|code| code.starts_with("22") || code == "42883")
}
