//! Turns a `Template` into a sqlx `QueryBuilder`. The text is DBased's own (fixed keywords and
//! quoted identifiers), so it never needs `AssertSqlSafe`, and every value is bound
//! (docs/PROJECT.md 13.8).

use sqlx::{Database, Encode, QueryBuilder, Type};

use crate::browse::{Bind, Part, Template};

pub(crate) fn query_builder<DB>(template: &Template) -> QueryBuilder<DB>
where
    DB: Database,
    <DB as Database>::Arguments: Default,
    String: for<'q> Encode<'q, DB> + Type<DB>,
    Option<String>: for<'q> Encode<'q, DB> + Type<DB>,
    i64: for<'q> Encode<'q, DB> + Type<DB>,
    f64: for<'q> Encode<'q, DB> + Type<DB>,
    Vec<u8>: for<'q> Encode<'q, DB> + Type<DB>,
{
    let mut builder = QueryBuilder::<DB>::new("");
    for part in template.parts() {
        match part {
            Part::Sql(text) => {
                builder.push(text);
            }
            Part::Bind(Bind::Null) => {
                builder.push_bind(Option::<String>::None);
            }
            Part::Bind(Bind::Text(text)) => {
                builder.push_bind(text.clone());
            }
            Part::Bind(Bind::Int(number)) => {
                builder.push_bind(*number);
            }
            Part::Bind(Bind::Float(number)) => {
                builder.push_bind(*number);
            }
            Part::Bind(Bind::Bytes(bytes)) => {
                builder.push_bind(bytes.clone());
            }
        }
    }
    builder
}
