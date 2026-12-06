//! A cautious guess at whether running a statement again can change data. Anything not
//! plainly a read counts as a possible write: a wrong "no" only costs one confirmation.

const READING_STARTS: [&str; 7] = [
    "select", "with", "values", "table", "show", "describe", "explain",
];

// @NOTE: looked for anywhere, comments and strings included, to stay on the safe side.
const WRITING_WORDS: [&str; 17] = [
    "alter", "call", "copy", "create", "delete", "do", "drop", "grant", "insert", "into", "lock",
    "merge", "nextval", "revoke", "setval", "truncate", "update",
];

pub fn is_clearly_read_only(sql: &str) -> bool {
    let start = words(skip_leading_noise(sql)).next();
    let starts_reading = start.is_some_and(|word| is_one_of(word, &READING_STARTS));
    starts_reading && !words(sql).any(|word| is_one_of(word, &WRITING_WORDS))
}

fn words(sql: &str) -> impl Iterator<Item = &str> {
    sql.split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .filter(|word| !word.is_empty())
}

fn is_one_of(word: &str, list: &[&str]) -> bool {
    list.iter().any(|known| word.eq_ignore_ascii_case(known))
}

/// Drops the whitespace, comments and opening parentheses before the first keyword.
fn skip_leading_noise(sql: &str) -> &str {
    let mut rest = sql;
    loop {
        rest = rest
            .trim_start_matches(|character: char| character.is_whitespace() || character == '(');
        if rest.starts_with("--") || rest.starts_with('#') {
            rest = rest.split_once('\n').map_or("", |(_, after)| after);
        } else if let Some(comment) = rest.strip_prefix("/*") {
            rest = comment.split_once("*/").map_or("", |(_, after)| after);
        } else {
            return rest;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_reads_are_recognised() {
        for sql in [
            "select * from orders",
            "  SELECT 1",
            "with recent as (select 1) select * from recent",
            "(select 1) union (select 2)",
            "-- totals\n/* by day */ select created_at, updated_at from orders",
            "show tables",
            "explain select 1",
            "values (1), (2)",
        ] {
            assert!(is_clearly_read_only(sql), "{sql}");
        }
    }

    #[test]
    fn anything_that_may_write_is_not() {
        for sql in [
            "insert into orders values (1) returning id",
            "update orders set total = 0 returning *",
            "with gone as (delete from orders returning *) select * from gone",
            "select * into backup from orders",
            "select nextval('orders_id_seq')",
            "select * from orders for update",
            "explain analyze delete from orders",
            "call refresh_totals()",
            "pragma user_version",
            "/* select */ vacuum",
            "-- only a comment",
            "/* unterminated select",
            "",
        ] {
            assert!(!is_clearly_read_only(sql), "{sql}");
        }
    }
}
