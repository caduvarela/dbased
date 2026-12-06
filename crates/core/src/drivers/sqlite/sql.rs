use dbased_sql::{Dialect, TokenKind, split_statements, tokenize};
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

/// The first keyword of a statement, lowercased, skipping blanks and comments.
pub(super) fn leading_keyword(sql: &str) -> String {
    let first = tokenize(sql, Dialect::Sqlite)
        .into_iter()
        .find(|token| !token.kind.is_trivia());
    match first {
        Some(token) if token.kind == TokenKind::Word => token.text(sql).to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// SQLite reports the change count of the connection's last data change, so it only belongs to a
/// statement that is itself a data change (docs/PROJECT.md 12.7).
pub(super) fn reports_rows_affected(sql: &str) -> bool {
    matches!(
        leading_keyword(sql).as_str(),
        "insert" | "update" | "delete" | "replace"
    )
}

/// Whether the statement is an `INSERT`, `UPDATE`, `DELETE` or `REPLACE`, with or without a
/// `WITH` clause. Its rows, if any, only come back once every change is made, and interrupting
/// it throws those changes away.
pub(super) fn changes_data(sql: &str) -> bool {
    let is_change = |word: &str| matches!(word, "insert" | "update" | "delete" | "replace");
    let keyword = leading_keyword(sql);
    if keyword != "with" {
        return is_change(&keyword);
    }
    // @NOTE: the main verb of a `WITH` statement is the first one outside every parenthesis.
    let mut depth = 0usize;
    for token in tokenize(sql, Dialect::Sqlite) {
        match (token.kind, token.text(sql)) {
            (TokenKind::Punctuation, "(") => depth += 1,
            (TokenKind::Punctuation, ")") => depth = depth.saturating_sub(1),
            (TokenKind::Word, text) if depth == 0 => {
                let word = text.to_ascii_lowercase();
                if is_change(&word) {
                    return true;
                }
                if matches!(word.as_str(), "select" | "values") {
                    return false;
                }
            }
            _ => {}
        }
    }
    false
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
    fn tells_data_changes_from_reads() {
        for sql in [
            "insert into t values (1) returning *",
            "UPDATE t SET a = 1",
            "with c(x) as (select 1) delete from t where a in c returning *",
            "with a as (select 1), b as materialized (select 2) insert into t select * from b",
        ] {
            assert!(changes_data(sql), "{sql}");
        }
        for sql in [
            "select replace('a', 'a', 'b')",
            "with c as (select 1) select replace(x, 1, 2) from c",
            "with recursive c(x) as (values (1) union all select x from c) select x from c",
            "create table t (a)",
        ] {
            assert!(!changes_data(sql), "{sql}");
        }
    }

    #[test]
    fn finds_the_leading_keyword() {
        assert_eq!(leading_keyword("\u{feff} -- a\n/* b */ SeLeCt 1"), "select");
        assert_eq!(leading_keyword("-- nothing"), "");
        assert!(reports_rows_affected("REPLACE INTO t VALUES (1)"));
        assert!(!reports_rows_affected("create table t(a)"));
        assert!(!reports_rows_affected("with c as (select 1) delete from t"));
    }
}
