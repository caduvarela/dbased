use crate::{Dialect, RunScope, needs_write_confirmation, statements_in};

const DIALECTS: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

fn asks_nowhere(statements: &[&str]) {
    for dialect in DIALECTS {
        for sql in statements {
            assert!(
                !needs_write_confirmation(sql, dialect),
                "{dialect:?} asked: {sql}"
            );
        }
    }
}

fn asks_everywhere(statements: &[&str]) {
    for dialect in DIALECTS {
        for sql in statements {
            assert!(
                needs_write_confirmation(sql, dialect),
                "{dialect:?} did not ask: {sql}"
            );
        }
    }
}

#[test]
fn a_plain_read_does_not_ask() {
    asks_nowhere(&[
        "select 1",
        "  -- why\n select * from t /* delete */",
        "with a as (select 1) select * from a",
        "select 'delete' from t",
        "explain select * from t",
        "show tables",
    ]);
}

#[test]
fn plain_transaction_control_does_not_ask() {
    asks_nowhere(&[
        "begin",
        "BEGIN WORK",
        "begin transaction",
        "begin isolation level serializable",
        "begin transaction isolation level repeatable read, read only, not deferrable",
        "begin isolation level read committed read write",
        "start transaction",
        "start transaction read only",
        "start transaction with consistent snapshot",
        "commit",
        "commit work",
        "commit and chain",
        "commit and no chain",
        "end",
        "end transaction",
        "rollback",
        "rollback transaction",
        "rollback to a",
        "rollback to savepoint a",
        "rollback work to savepoint a",
        "savepoint a",
        "release a",
        "release savepoint a",
        "commit -- done",
    ]);
}

#[test]
fn a_quoted_savepoint_does_not_ask() {
    let quoted = "rollback to savepoint \"a b\"";
    assert!(!needs_write_confirmation(quoted, Dialect::Postgres));
    assert!(!needs_write_confirmation("release `a b`", Dialect::MySql));
    // A string there on MySQL, so it is not understood.
    assert!(needs_write_confirmation(quoted, Dialect::MySql));
}

#[test]
fn sqlite_locking_modes_do_not_ask() {
    for sql in [
        "begin immediate",
        "begin deferred transaction",
        "begin exclusive",
    ] {
        assert!(!needs_write_confirmation(sql, Dialect::Sqlite), "{sql}");
        assert!(needs_write_confirmation(sql, Dialect::Postgres), "{sql}");
    }
}

#[test]
fn everything_else_asks() {
    asks_everywhere(&[
        "insert into t values (1)",
        "update t set a = 1",
        "delete from t",
        "drop table t",
        "create table t (a int)",
        "truncate t",
        "with a as (delete from t returning *) select * from a",
        "select * into u from t",
        "explain analyze delete from t",
        "explain analyze refresh materialized view v",
        "set search_path to public",
        "use shop",
        "call p()",
        "do something",
        "vacuum",
        "pragma journal_mode = wal",
        "gibberish",
        "commit prepared 'x'",
        "rollback prepared 'x'",
        "commit; drop table t",
        "begin delete from t",
        "begin; delete from t; end",
        "release savepoint a b",
        "start slave",
        "set transaction read only",
        "begin isolation level chaos",
    ]);
}

#[test]
fn a_comment_the_server_runs_asks_on_mysql() {
    for sql in [
        "commit /*! , drop table t */",
        "select 1 /*M! , sleep(1) */",
    ] {
        assert!(needs_write_confirmation(sql, Dialect::MySql), "{sql}");
    }
}

fn texts(script: &str, scope: RunScope) -> Option<Vec<&str>> {
    let spans = statements_in(script, scope, Dialect::Postgres)?;
    Some(spans.iter().map(|span| span.text(script)).collect())
}

#[test]
fn a_run_takes_the_statements_of_its_scope() {
    let script = "select 1; delete from t; select 2";

    assert_eq!(
        texts(script, RunScope::All),
        Some(vec!["select 1", "delete from t", "select 2"])
    );
    assert_eq!(
        texts(script, RunScope::Current { cursor: 12 }),
        Some(vec!["delete from t"])
    );
    let selection = RunScope::Selection { start: 10, end: 33 };
    assert_eq!(
        texts(script, selection),
        Some(vec!["delete from t", "select 2"])
    );
    assert_eq!(texts("-- nothing", RunScope::All), Some(Vec::new()));
}

#[test]
fn a_selection_outside_the_script_is_refused() {
    for (start, end) in [(3, 2), (0, 99), (1, 2)] {
        assert_eq!(texts("é", RunScope::Selection { start, end }), None);
    }
}
