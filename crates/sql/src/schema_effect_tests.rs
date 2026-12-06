#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::{Dialect, SchemaChangeTracker, SchemaEffect, schema_effect};

const ALL: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

fn check(dialects: &[Dialect], expected: SchemaEffect, statements: &[&str]) {
    for dialect in dialects {
        for statement in statements {
            assert_eq!(
                schema_effect(statement, *dialect),
                expected,
                "{dialect:?}: {statement}"
            );
        }
    }
}

#[test]
fn reads_data_changes_and_session_statements_leave_the_schema_alone() {
    check(
        &ALL,
        SchemaEffect::Unchanged,
        &[
            "select 1",
            "  -- create table t\n SELECT 'drop table t'",
            "/* drop */ (select 1) union (select 2)",
            "with c as (select 1) select * from c",
            "values (1)",
            "show tables",
            "explain select 1",
            "explain create table t (a int)",
            "explain analyze select 1",
            "insert into t values ('create')",
            "update t set a = 1",
            "delete from t",
            "replace into t values (1)",
            "with c as (select 1) insert into t select * from c",
            "merge into t using s on t.a = s.a when matched then delete",
            "set x = 1",
            "begin",
            "start transaction",
            "savepoint s",
            "rollback to savepoint s",
            "analyze",
            "vacuum",
            "prepare p as select 1",
            "",
            "-- only a comment",
        ],
    );
}

#[test]
fn ddl_dynamic_sql_and_unknown_statements_may_change_the_schema() {
    check(
        &ALL,
        SchemaEffect::MayChange,
        &[
            "create table t (a int)",
            "  /* note */ CREATE VIEW v AS SELECT 1",
            "alter table t add b int",
            "drop table t",
            "truncate t",
            "rename table t to u",
            "comment on table t is 'x'",
            "grant select on t to u",
            "revoke select on t from u",
            "do $$ begin end $$",
            "call migrate()",
            "execute prepared",
            "explain analyze create table t as select 1",
            "frobnicate the database",
            "\"quoted\" first",
            "start slave",
            "commit prepared 'x'",
        ],
    );
}

#[test]
fn dialect_specific_forms() {
    use Dialect::{MySql, Postgres, Sqlite};
    check(
        &[Postgres],
        SchemaEffect::MayChange,
        &[
            "select * into copy from t",
            "with c as (select 1) select * into copy from c",
            "explain (analyze, buffers) select * into copy from t",
        ],
    );
    check(
        &[MySql],
        SchemaEffect::Unchanged,
        &["select a into @x from t", "# drop\nselect 1", "use shop"],
    );
    check(
        &[MySql],
        SchemaEffect::MayChange,
        &["select 1 /*! , drop_it() */", "end"],
    );
    check(
        &[Sqlite],
        SchemaEffect::MayChange,
        &["attach 'other.db' as other", "detach other"],
    );
    check(
        &[Sqlite],
        SchemaEffect::Unchanged,
        &[
            "pragma foreign_keys = on",
            "insert or replace into t values (1)",
        ],
    );
    check(&[Sqlite], SchemaEffect::MayCommit, &["release s"]);
    check(
        &[Postgres, MySql],
        SchemaEffect::Unchanged,
        &["release savepoint s"],
    );
    check(
        &[Postgres, Sqlite],
        SchemaEffect::Commit,
        &["end", "END TRANSACTION"],
    );
    check(&[Postgres], SchemaEffect::Rollback, &["abort"]);
}

#[test]
fn transaction_ends_are_recognised() {
    check(&ALL, SchemaEffect::Commit, &["commit", "COMMIT AND CHAIN"]);
    check(&ALL, SchemaEffect::Rollback, &["rollback", "rollback work"]);
}

#[test]
fn a_text_carrying_several_statements_may_change_the_schema() {
    check(&ALL, SchemaEffect::MayChange, &["select 1; drop table t"]);
}

#[test]
fn a_commit_publishes_an_earlier_change_once() {
    for dialect in ALL {
        let mut tracker = SchemaChangeTracker::default();
        assert!(!tracker.observe("commit", dialect, true));
        assert!(!tracker.observe("begin", dialect, true));
        assert!(tracker.observe("create table t (a int)", dialect, true));
        assert!(!tracker.observe("insert into t values (1)", dialect, true));
        assert!(tracker.observe("commit", dialect, false), "a failed commit");
        assert!(tracker.observe("commit", dialect, true));
        assert!(!tracker.observe("commit", dialect, true));
    }
}

#[test]
fn a_rollback_or_a_closed_session_forgets_the_change() {
    let mut tracker = SchemaChangeTracker::default();
    assert!(tracker.observe("drop table t", Dialect::Postgres, false));
    assert!(!tracker.observe("rollback to s", Dialect::Postgres, true));
    assert!(!tracker.observe("rollback", Dialect::Postgres, true));
    assert!(!tracker.observe("commit", Dialect::Postgres, true));
    assert!(tracker.observe("drop table t", Dialect::Postgres, true));
    tracker.session_ended();
    assert!(!tracker.observe("commit", Dialect::Postgres, true));
}

#[test]
fn releasing_a_sqlite_savepoint_may_publish_the_change() {
    let mut tracker = SchemaChangeTracker::default();
    assert!(!tracker.observe("release s", Dialect::Sqlite, true));
    assert!(tracker.observe("create table t (a)", Dialect::Sqlite, true));
    assert!(tracker.observe("release inner_savepoint", Dialect::Sqlite, true));
    assert!(tracker.observe("release s", Dialect::Sqlite, true));
}
