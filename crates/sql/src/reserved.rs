//! Words that cannot name an object unquoted, one list for all dialects since extra quotes are
//! harmless: Postgres 17 `pg_get_keywords()` with `catcode` `R` or `T`, MySQL 8.4
//! `information_schema.KEYWORDS` with `RESERVED = 1`, and SQLite 3.51's keywords.

/// Sorted, for binary search.
#[rustfmt::skip]
pub(crate) const RESERVED_WORDS: &[&str] = &[
    "abort", "accessible", "action", "add", "after", "all", "alter", "always", "analyse",
    "analyze", "and", "any", "array", "as", "asc", "asensitive", "asymmetric", "attach",
    "authorization", "autoincrement", "before", "begin", "between", "bigint", "binary", "blob",
    "both", "by", "call", "cascade", "case", "cast", "change", "char", "character", "check",
    "collate", "collation", "column", "commit", "concurrently", "condition", "conflict",
    "constraint", "continue", "convert", "create", "cross", "cume_dist", "current",
    "current_catalog", "current_date", "current_role", "current_schema", "current_time",
    "current_timestamp", "current_user", "cursor", "database", "databases", "day_hour",
    "day_microsecond", "day_minute", "day_second", "dec", "decimal", "declare", "default",
    "deferrable", "deferred", "delayed", "delete", "dense_rank", "desc", "describe", "detach",
    "deterministic", "distinct", "distinctrow", "div", "do", "double", "drop", "dual", "each",
    "else", "elseif", "empty", "enclosed", "end", "escape", "escaped", "except", "exclude",
    "exclusive", "exists", "exit", "explain", "fail", "false", "fetch", "filter", "first",
    "first_value", "float", "float4", "float8", "following", "for", "force", "foreign", "freeze",
    "from", "full", "fulltext", "function", "generated", "get", "glob", "grant", "group",
    "grouping", "groups", "having", "high_priority", "hour_microsecond", "hour_minute",
    "hour_second", "if", "ignore", "ilike", "immediate", "in", "index", "indexed", "infile",
    "initially", "inner", "inout", "insensitive", "insert", "instead", "int", "int1", "int2",
    "int3", "int4", "int8", "integer", "intersect", "interval", "into", "io_after_gtids",
    "io_before_gtids", "is", "isnull", "iterate", "join", "json_table", "key", "keys", "kill",
    "lag", "last", "last_value", "lateral", "lead", "leading", "leave", "left", "like", "limit",
    "linear", "lines", "load", "localtime", "localtimestamp", "lock", "long", "longblob",
    "longtext", "loop", "low_priority", "match", "materialized", "maxvalue", "mediumblob",
    "mediumint", "mediumtext", "middleint", "minute_microsecond", "minute_second", "mod",
    "modifies", "natural", "no", "no_write_to_binlog", "not", "nothing", "notnull", "nth_value",
    "ntile", "null", "nulls", "numeric", "of", "offset", "on", "only", "optimize",
    "optimizer_costs", "option", "optionally", "or", "order", "others", "out", "outer", "outfile",
    "over", "overlaps", "partition", "percent_rank", "placing", "plan", "pragma", "preceding",
    "precision", "primary", "procedure", "purge", "query", "raise", "range", "rank", "read",
    "read_write", "reads", "real", "recursive", "references", "regexp", "reindex", "release",
    "rename", "repeat", "replace", "require", "resignal", "restrict", "return", "returning",
    "revoke", "right", "rlike", "rollback", "row", "row_number", "rows", "savepoint", "schema",
    "schemas", "second_microsecond", "select", "sensitive", "separator", "session_user", "set",
    "show", "signal", "similar", "smallint", "some", "spatial", "specific", "sql",
    "sql_big_result", "sql_calc_found_rows", "sql_small_result", "sqlexception", "sqlstate",
    "sqlwarning", "ssl", "starting", "stored", "straight_join", "symmetric", "system",
    "system_user", "table", "tablesample", "temp", "temporary", "terminated", "then", "ties",
    "tinyblob", "tinyint", "tinytext", "to", "trailing", "transaction", "trigger", "true",
    "unbounded", "undo", "union", "unique", "unlock", "unsigned", "update", "usage", "use",
    "user", "using", "utc_date", "utc_time", "utc_timestamp", "vacuum", "values", "varbinary",
    "varchar", "varcharacter", "variadic", "varying", "verbose", "view", "virtual", "when",
    "where", "while", "window", "with", "without", "write", "xor", "year_month", "zerofill",
];

/// Whether any of the three databases refuses `word` as a bare name, whatever its case.
pub fn is_reserved(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    RESERVED_WORDS.binary_search(&lower.as_str()).is_ok()
}
