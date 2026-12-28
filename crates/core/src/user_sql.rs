use std::fmt;

use dbased_commands::{Parameter, Parameters};
use dbased_sql::Dialect;
use sqlx::AssertSqlSafe;
use tokio_util::sync::CancellationToken;

use crate::bound_sql::{BoundSql, bind_values};
use crate::{CoreError, RowSink, Session, StatementOutcome};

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
            let mut counted = bound.clone();
            counted.sql = count_of(&bound.sql);
            counted.prefix_characters += COUNT_PREFIX.chars().count();
            counted
        });
        Self {
            typed: count_of(&statement.typed),
            bound,
        }
    }

    /// A statement of a run: with the run's values, or as written.
    pub(crate) fn for_run(
        statement: &str,
        dialect: Dialect,
        parameters: &Parameters,
    ) -> Result<Self, CoreError> {
        match parameters {
            Parameters::AsWritten => Ok(Self::new(statement)),
            Parameters::Values(values) => Self::with_parameters(statement, dialect, values),
        }
    }

    /// Where a position of the server's, counted in the text that was sent, is in this text.
    fn typed_position(&self, sent: u32) -> u32 {
        let Some(bound) = self.bound() else {
            return sent;
        };
        // @NOTE: what `counting` put in front is in both texts, so it is left where it is.
        let prefix = u32::try_from(bound.prefix_characters).unwrap_or(u32::MAX);
        match sent.checked_sub(prefix).filter(|position| *position > 0) {
            Some(position) => prefix + bound.positions.typed_position(position),
            None => sent,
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

/// `Session::execute`, with the position of the server's error in the text the user typed.
pub(crate) async fn execute_typed(
    session: &mut dyn Session,
    sql: UserSql,
    sink: RowSink,
    token: CancellationToken,
) -> Result<StatementOutcome, CoreError> {
    let positions = sql.bound().is_some().then(|| sql.clone());
    let mut outcome = session.execute(sql, sink, token).await?;
    if let (Some(sent), Some(error)) = (positions, outcome.server_error.as_mut()) {
        error.position = error.position.map(|position| sent.typed_position(position));
    }
    Ok(outcome)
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
    fn an_error_position_is_in_the_typed_text_counted_or_not() {
        let value = Parameter {
            name: ":customer".to_owned(),
            value: ParameterValue::Null,
            secret: false,
        };
        // @NOTE: Postgres is the database that reports positions.
        let typed = "select :customer, x";
        let sql = UserSql::with_parameters(typed, Dialect::Postgres, &[value]).unwrap();
        let sent = assert_user_sql(&sql).into_sql_str().as_str().to_owned();
        let in_sent = u32::try_from(sent.find('x').unwrap()).unwrap() + 1;
        let in_typed = u32::try_from(typed.find('x').unwrap()).unwrap() + 1;

        assert_eq!(sql.typed_position(in_sent), in_typed);

        let counting = UserSql::counting(&sql);
        let prefix = u32::try_from(COUNT_PREFIX.chars().count()).unwrap();
        assert_eq!(counting.typed_position(prefix + in_sent), prefix + in_typed);
        assert_eq!(counting.typed_position(3), 3);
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
