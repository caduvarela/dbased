use dbased_sql::{Dialect, first_keyword};

/// Cheap guess whether a statement returns rows, used only to decide if a
/// prepare is worth it to get headers for an empty result (docs/PROJECT.md 2.3).
pub(super) fn looks_row_returning(sql: &str) -> bool {
    matches!(
        first_keyword(sql, Dialect::Postgres).as_str(),
        "select" | "with" | "values" | "table" | "show" | "explain" | "fetch"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_row_returning_statements() {
        for sql in [
            "select 1",
            "  SELECT 1",
            "(select 1)",
            "-- note\nwith x as (select 1) select * from x",
            "/* c */ values (1)",
            "show search_path",
        ] {
            assert!(looks_row_returning(sql), "{sql}");
        }
    }

    #[test]
    fn rejects_statements_without_rows() {
        for sql in [
            "insert into t values (1)",
            "create table t()",
            "",
            "-- only comment",
        ] {
            assert!(!looks_row_returning(sql), "{sql}");
        }
    }
}
