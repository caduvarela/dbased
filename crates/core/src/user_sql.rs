use std::fmt;

use sqlx::AssertSqlSafe;

/// What `counting` puts in front; error positions from the server include it.
pub(crate) const COUNT_PREFIX: &str = "SELECT count(*) FROM (\n";

/// SQL text typed by the user. It is the only SQL a driver may execute as-is
/// (docs/PROJECT.md 1.2); statements DBased assembles never become `UserSql`.
#[derive(Clone, PartialEq, Eq)]
pub struct UserSql(String);

impl UserSql {
    pub fn new(sql: impl Into<String>) -> Self {
        Self(sql.into())
    }

    /// The count of the rows of one query the user typed (docs/PROJECT.md 26.2): their text,
    /// as written, inside a fixed one. The line breaks keep a trailing `--` comment from
    /// swallowing the end.
    pub(crate) fn counting(statement: &UserSql) -> Self {
        Self(format!("{COUNT_PREFIX}{}\n) AS t", statement.as_str()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// @NOTE: user SQL can carry secrets (`ALTER ROLE ... PASSWORD`), so it is never printed.
impl fmt::Debug for UserSql {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "UserSql({} bytes)", self.0.len())
    }
}

/// The single place user SQL becomes executable text. SQL assembled by DBased
/// must never pass through here.
pub(crate) fn assert_user_sql(sql: &UserSql) -> AssertSqlSafe<String> {
    AssertSqlSafe(sql.as_str().to_owned())
}

#[cfg(test)]
mod tests {
    use sqlx::SqlSafeStr;

    use super::*;

    #[test]
    fn debug_does_not_print_the_sql() {
        let sql = UserSql::new("ALTER ROLE app PASSWORD 'hunter2'");
        assert!(!format!("{sql:?}").contains("hunter2"));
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
