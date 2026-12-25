//! Recognizes the private tables of virtual tables. `pragma_table_list` knows them, but its
//! first use in a connection is quadratic in the number of views (docs/PROJECT.md 14.3).

use dbased_sql::{Dialect, tokenize};

/// The suffixes of the shadow tables that the module of a `CREATE VIRTUAL TABLE` keeps: the
/// table `V_suffix` belongs to the virtual table `V`.
pub(super) fn suffixes(create_sql: &str) -> &'static [&'static str] {
    let tokens = tokenize(create_sql, Dialect::Sqlite);
    let mut words = tokens
        .iter()
        .filter(|token| !token.kind.is_trivia())
        .map(|token| token.text(create_sql));
    if !words.any(|word| word.eq_ignore_ascii_case("using")) {
        return &[];
    }
    let module = words
        .next()
        .unwrap_or_default()
        .trim_matches(['"', '\'', '`', '[', ']'])
        .to_ascii_lowercase();
    match module.as_str() {
        "fts3" | "fts4" => &["content", "docsize", "segdir", "segments", "stat"],
        "fts5" => &["config", "content", "data", "docsize", "idx"],
        "rtree" | "rtree_i32" | "geopoly" => &["node", "parent", "rowid"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_module_however_it_is_written() {
        for sql in [
            "CREATE VIRTUAL TABLE t USING fts5(a)",
            "create virtual table \"using\" using FTS5(a)",
            "CREATE VIRTUAL TABLE t /* c */ USING \"fts5\"(a)",
        ] {
            assert!(suffixes(sql).contains(&"idx"), "{sql}");
        }
    }

    #[test]
    fn a_module_without_shadow_tables_has_none() {
        assert!(suffixes("CREATE VIRTUAL TABLE t USING dbstat").is_empty());
        assert!(suffixes("CREATE TABLE t (a)").is_empty());
        assert!(suffixes("").is_empty());
    }
}
