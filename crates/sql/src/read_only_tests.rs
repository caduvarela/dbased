use crate::{Dialect, is_clearly_read_only};

const DIALECTS: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

#[test]
fn plain_reads_pass_on_every_dialect() {
    for sql in [
        "select * from orders",
        "  SELECT 1;",
        "with recent as (select 1) select * from recent",
        "(select 1) union (select 2)",
        "-- totals\n/* by day */ select created_at, updated_at from orders",
        "select 'delete from orders; drop table t' -- insert",
        "select replace(name, 'a', 'b') from orders",
        "values (1), (2)",
        "explain select 1",
    ] {
        for dialect in DIALECTS {
            assert!(is_clearly_read_only(sql, dialect), "{dialect:?}: {sql}");
        }
    }
}

#[test]
fn anything_that_may_write_fails_on_every_dialect() {
    for sql in [
        "insert into t values (1) returning *",
        "update t set a = 1 returning *",
        "delete from t returning *",
        "replace into t values (1)",
        "with x as (insert into t values (1) returning *) select * from x",
        "with x as (select 1) delete from t returning *",
        "with x as (select 1) replace into t select * from x",
        "select * into backup from orders",
        "select * from orders for update",
        "select nextval('s')",
        "explain analyze delete from orders",
        "explain analyze execute prepared",
        "call refresh_totals()",
        "do $$ begin end $$",
        "copy t to stdout",
        "pragma user_version = 2",
        "create table t (a int)",
        "begin",
        "select 1; delete from t",
        "select 1; select 2",
        "-- only a comment",
        "",
    ] {
        for dialect in DIALECTS {
            assert!(!is_clearly_read_only(sql, dialect), "{dialect:?}: {sql}");
        }
    }
}

#[test]
fn quoting_follows_the_dialect() {
    assert!(is_clearly_read_only(
        "select $$ delete $$",
        Dialect::Postgres
    ));
    assert!(is_clearly_read_only(
        "select `delete` from t",
        Dialect::MySql
    ));
    assert!(is_clearly_read_only(
        "select [delete] from t",
        Dialect::Sqlite
    ));
    assert!(is_clearly_read_only("select 1 # delete", Dialect::MySql));
    assert!(!is_clearly_read_only(
        "select 1 /*! , insert_log() into @x */",
        Dialect::MySql
    ));
    assert!(!is_clearly_read_only("show create table t", Dialect::MySql));
    assert!(is_clearly_read_only("show tables", Dialect::MySql));
    assert!(is_clearly_read_only("describe t", Dialect::MySql));
}

// The stated limit: the text cannot tell what a function does.
#[test]
fn a_function_with_side_effects_is_not_detected() {
    assert!(is_clearly_read_only(
        "select record_visit(id) from pages",
        Dialect::Postgres
    ));
}
