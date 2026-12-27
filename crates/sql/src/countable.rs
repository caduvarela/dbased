use crate::keyword::leading_word;
use crate::read_only::is_clearly_read_only;
use crate::scanner::tokenize;
use crate::token::Dialect;

const QUERY_STARTS: [&str; 4] = ["select", "with", "values", "table"];

/// Whether the rows of the text can be counted by running it inside a subquery: one statement,
/// clearly read-only, and a query. `SHOW` and `EXPLAIN` read but cannot be nested.
pub fn is_countable(source: &str, dialect: Dialect) -> bool {
    if !is_clearly_read_only(source, dialect) {
        return false;
    }
    let tokens = tokenize(source, dialect);
    leading_word(source, &tokens).is_some_and(|word| {
        QUERY_STARTS
            .iter()
            .any(|start| word.eq_ignore_ascii_case(start))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_queries_that_read() {
        let countable = [
            "select 1",
            "  -- note\nSELECT * FROM t; -- tail",
            "with a as (select 1) select * from a",
            "values (1), (2)",
            "table t",
        ];
        for sql in countable {
            assert!(is_countable(sql, Dialect::Postgres), "{sql}");
        }
        let refused = [
            "",
            "show search_path",
            "explain select 1",
            "describe t",
            "delete from t",
            "select 1; select 2",
            "select * into copy from t",
            "select * from t for update",
        ];
        for sql in refused {
            assert!(!is_countable(sql, Dialect::Postgres), "{sql}");
        }
    }
}
