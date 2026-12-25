use crate::{Dialect, first_keyword};

const ALL_DIALECTS: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

#[test]
fn finds_the_first_keyword_in_every_dialect() {
    let cases = [
        ("select 1", "select"),
        ("  SELECT 1", "select"),
        ("(select 1)", "select"),
        ("-- note\nwith x as (select 1) select * from x", "with"),
        ("/* c */ values (1)", "values"),
        ("/* c */ values row(1)", "values"),
        ("/* c */ call report();", "call"),
        ("show search_path", "show"),
        ("show tables", "show"),
        ("describe t", "describe"),
        ("insert into t values (1)", "insert"),
        ("create table t()", "create"),
        ("REPLACE INTO t VALUES (1)", "replace"),
        ("EXECUTE prepared_call", "execute"),
        (";select 1;;", "select"),
        ("", ""),
        ("-- only comment", ""),
        ("-- nothing", ""),
        ("'select'", ""),
    ];
    for dialect in ALL_DIALECTS {
        for (source, expected) in cases {
            assert_eq!(first_keyword(source, dialect), expected, "{source}");
        }
    }
}

#[test]
fn follows_the_comment_forms_of_the_dialect() {
    assert_eq!(first_keyword("# note\nselect 1", Dialect::MySql), "select");
    assert_eq!(
        first_keyword("\u{feff} -- a\n/* b */ SeLeCt 1", Dialect::Sqlite),
        "select"
    );
}
