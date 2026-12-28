//! A statement with values (docs/PROJECT.md 29.2): the extended protocol with values and rows
//! in the server's text format, so the results arrive as they do without values.

use secrecy::ExposeSecret as _;
use sqlx::encode::{Encode, IsNull};
use sqlx::error::BoxDynError;
use sqlx::postgres::types::Oid;
use sqlx::postgres::{PgArgumentBuffer, PgArguments, PgTypeInfo};
use sqlx::query::Query;
use sqlx::{Arguments as _, Postgres, Type};

use super::errors::map_sqlx_error;
use crate::CoreError;
use crate::bound_sql::{BoundSql, BoundValue};
use crate::user_sql::{UserSql, assert_user_sql};

/// One value as the server's input text, declared as `oid`; 0 lets the server decide.
struct Written<'a> {
    text: Option<&'a str>,
    oid: u32,
}

impl Type<Postgres> for Written<'_> {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_oid(Oid(0))
    }
}

impl<'q> Encode<'q, Postgres> for Written<'_> {
    fn encode_by_ref(&self, buffer: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
        let Some(text) = self.text else {
            return Ok(IsNull::Yes);
        };
        buffer.extend_from_slice(text.as_bytes());
        Ok(IsNull::No)
    }

    fn produces(&self) -> Option<PgTypeInfo> {
        Some(PgTypeInfo::with_oid(Oid(self.oid)))
    }
}

/// The types to declare, in the order of the markers.
pub(super) fn declared_types(sql: &UserSql) -> Vec<PgTypeInfo> {
    let types = sql.bound().map(|bound| bound.server_types.as_slice());
    types
        .unwrap_or_default()
        .iter()
        .map(|oid| PgTypeInfo::with_oid(Oid(*oid)))
        .collect()
}

pub(super) fn query<'q>(
    sql: &UserSql,
    bound: &BoundSql,
) -> Result<Query<'q, Postgres, PgArguments>, CoreError> {
    let mut arguments = PgArguments::default();
    arguments.use_text_format();
    for (value, oid) in bound.values.iter().zip(&bound.server_types) {
        let text = match value {
            BoundValue::Null => None,
            BoundValue::Text(text) => Some(text.expose_secret()),
            // @NOTE: binding Postgres makes no other kind, and one would not be text.
            _ => return Err(CoreError::Protocol("a value that is not text".into())),
        };
        arguments
            .add(Written { text, oid: *oid })
            .map_err(|error| map_sqlx_error(sqlx::Error::Encode(error)))?;
    }
    Ok(sqlx::query_with(assert_user_sql(sql), arguments).persistent(false))
}
