use std::fmt;

use dbased_commands::Parameter;
use dbased_sql::Dialect;
use sqlx::AssertSqlSafe;

use crate::CoreError;
use crate::bound_sql::{BoundSql, bind_values};

/// What `counting` puts in front; error positions from the server include it.
pub(crate) const COUNT_PREFIX: &str = "SELECT count(*) FROM (\n";

/// SQL text typed by the user. It is the only SQL a driver may execute as-is
/// (docs/PROJECT.md 1.2); statements DBased assembles never become `UserSql`.
#[derive(Clone)]
pub struct UserSql {
    typed: String,
    bound: Option<Box<BoundSql>>,
}

impl UserSql {
    pub fn new(sql: impl Into<String>) -> Self {
        Self {
            typed: sql.into(),
            bound: None,
        }
    }

    /// One statement to run with values for its names (docs/PROJECT.md 29.2): the text the user
    /// typed, and beside it the same text with nothing but its markers changed to the
    /// database's. A statement without names is as `new` makes it.
    pub fn with_parameters(
        statement: impl Into<String>,
        dialect: Dialect,
        parameters: &[Parameter],
    ) -> Result<Self, CoreError> {
        let typed = statement.into();
        let bound = bind_values(&typed, dialect, parameters)?.map(Box::new);
        Ok(Self { typed, bound })
    }

    /// The count of the rows of one query the user typed (docs/PROJECT.md 26.2): their text,
    /// as written, inside a fixed one. The line breaks keep a trailing `--` comment from
    /// swallowing the end.
    pub(crate) fn counting(statement: &UserSql) -> Self {
        let count_of = |text: &str| format!("{COUNT_PREFIX}{text}\n) AS t");
        let bound = statement.bound.as_ref().map(|bound| {
            let sql = count_of(&bound.sql);
            let values = bound.values.clone();
            Box::new(BoundSql { sql, values })
        });
        Self {
            typed: count_of(&statement.typed),
            bound,
        }
    }

    /// The text as typed, which is what every check reads.
    pub fn as_str(&self) -> &str {
        &self.typed
    }

    /// The values to send, with the text that takes them.
    pub(crate) fn bound(&self) -> Option<&BoundSql> {
        self.bound.as_deref()
    }
}

// @NOTE: user SQL can carry secrets (`ALTER ROLE ... PASSWORD`), so it is never printed.
impl fmt::Debug for UserSql {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "UserSql({} bytes)", self.typed.len())
    }
}

/// The single place user SQL becomes executable text. SQL assembled by DBased
/// must never pass through here. With values, this is the text that has the markers, so it
/// must be sent with them.
pub(crate) fn assert_user_sql(sql: &UserSql) -> AssertSqlSafe<String> {
    let sent = sql.bound().map_or(sql.as_str(), |bound| &bound.sql);
    AssertSqlSafe(sent.to_owned())
}

#[cfg(test)]
mod tests {
    use dbased_commands::{ParameterKind, ParameterText, ParameterValue};
    use secrecy::SecretString;
    use sqlx::SqlSafeStr;

    use super::*;

    #[test]
    fn debug_does_not_print_the_sql() {
        let sql = UserSql::new("ALTER ROLE app PASSWORD 'hunter2'");
        assert!(!format!("{sql:?}").contains("hunter2"));
    }

    #[test]
    fn a_count_keeps_the_values_and_debug_shows_none() {
        let value = Parameter {
            name: ":a".to_owned(),
            value: ParameterValue::One(ParameterText {
                text: SecretString::from("hunter2"),
                kind: ParameterKind::Automatic,
            }),
            secret: true,
        };
        let statement = UserSql::with_parameters("select :a", Dialect::MySql, &[value]).unwrap();

        let counting = UserSql::counting(&statement);

        assert_eq!(
            counting.as_str(),
            "SELECT count(*) FROM (\nselect :a\n) AS t"
        );
        assert_eq!(
            assert_user_sql(&counting).into_sql_str().as_str(),
            "SELECT count(*) FROM (\nselect ?\n) AS t"
        );
        assert_eq!(counting.bound().unwrap().values.len(), 1);
        assert!(!format!("{counting:?}").contains("hunter2"));
    }

    #[test]
    fn keeps_the_text_untouched() {
        let sql = UserSql::new("  select 1 ;  ");
        assert_eq!(sql.as_str(), "  select 1 ;  ");
    }

    #[test]
    fn conversion_keeps_the_text_exactly() {
        let sql = UserSql::new("select 'a'; -- tail");
        assert_eq!(
            assert_user_sql(&sql).into_sql_str().as_str(),
            "select 'a'; -- tail"
        );
    }
}
