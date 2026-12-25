use dbased_sql::{Dialect, first_keyword, split_statements};
use sqlx::AssertSqlSafe;

use crate::UserSql;

/// The single place user SQL becomes executable text. SQL assembled by DBased
/// must never pass through here.
pub(super) fn assert_user_sql(sql: &UserSql) -> AssertSqlSafe<String> {
    AssertSqlSafe(sql.as_str().to_owned())
}

/// Why a text must never reach SQLite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    /// SQLite runs every statement of a string, so only the splitter stands between a script
    /// and running all of it (docs/PROJECT.md 12.8).
    SeveralStatements,
    /// SQLite stops parsing at a NUL byte without consuming it, and sqlx then retries forever.
    NulByte,
}

impl Refusal {
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::SeveralStatements => "only one statement can run at a time; nothing was run",
            Self::NulByte => "the statement contains a NUL byte; nothing was run",
        }
    }
}

pub(super) fn refusal(sql: &str) -> Option<Refusal> {
    if sql.contains('\0') {
        return Some(Refusal::NulByte);
    }
    if split_statements(sql, Dialect::Sqlite).len() > 1 {
        return Some(Refusal::SeveralStatements);
    }
    None
}

/// SQLite reports the change count of the connection's last data change, so it only belongs to a
/// statement that is itself a data change (docs/PROJECT.md 12.7).
pub(super) fn reports_rows_affected(sql: &str) -> bool {
    matches!(
        first_keyword(sql, Dialect::Sqlite).as_str(),
        "insert" | "update" | "delete" | "replace"
    )
}

#[cfg(test)]
mod tests {
    use sqlx::SqlSafeStr;

    use super::*;

    #[test]
    fn conversion_keeps_the_text_exactly() {
        let sql = UserSql::new("select 'a'; -- tail");
        assert_eq!(
            assert_user_sql(&sql).into_sql_str().as_str(),
            "select 'a'; -- tail"
        );
    }

    #[test]
    fn refuses_scripts_and_nul_bytes() {
        assert_eq!(
            refusal("select 1; drop table t"),
            Some(Refusal::SeveralStatements)
        );
        assert_eq!(refusal("select 1\0"), Some(Refusal::NulByte));
        assert_eq!(refusal("\0"), Some(Refusal::NulByte));
    }

    #[test]
    fn accepts_one_statement_however_it_is_written() {
        for sql in [
            "select 1",
            "select ';' ; -- trailing; comment",
            ";select 1;;",
            "create trigger t after insert on a begin delete from b; delete from c; end",
            "",
            "-- only a comment",
        ] {
            assert_eq!(refusal(sql), None, "{sql}");
        }
    }

    #[test]
    fn only_data_changes_report_rows_affected() {
        assert!(reports_rows_affected("REPLACE INTO t VALUES (1)"));
        assert!(!reports_rows_affected("create table t(a)"));
        assert!(!reports_rows_affected("with c as (select 1) delete from t"));
    }
}
