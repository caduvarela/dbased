use crate::{Dialect, TransactionEffect, split_statements, transaction_effect};
use TransactionEffect::{
    CannotRunInside, CommitsFirst, ControlsTransaction, MayWrite, NothingToSave,
};

const DIALECTS: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

fn check(dialect: Dialect, expected: TransactionEffect, statements: &[&str]) {
    for sql in statements {
        let effect = transaction_effect(sql, dialect);
        assert_eq!(effect, expected, "{dialect:?}: {sql}");
    }
}

fn check_everywhere(expected: TransactionEffect, statements: &[&str]) {
    for dialect in DIALECTS {
        check(dialect, expected, statements);
    }
}

#[test]
fn reads_open_nothing() {
    check_everywhere(
        NothingToSave,
        &[
            "select 1",
            "SeLeCt * from t",
            "  -- delete\n /* drop */ select 'insert' from t",
            "(select 1)",
            "with a as (select 1) select * from a",
            "values (1)",
            "explain select * from t",
            "select \"delete\" from t",
        ],
    );
}

#[test]
fn writes_and_doubt_may_write() {
    check_everywhere(
        MayWrite,
        &[
            "insert into t values (1)",
            "update t set a = 1",
            "delete from t",
            "with a as (delete from t returning *) select * from a",
            "select * into u from t",
            "select * from t for update",
            "explain analyze delete from t",
            "call p()",
            "gibberish",
            "",
            "  -- only a comment",
            "'commit'",
            "\"begin\"",
            "select 1; delete from t",
        ],
    );
}

#[test]
fn transaction_control_is_sent_as_typed() {
    check_everywhere(
        ControlsTransaction,
        &[
            "begin",
            "BEGIN WORK",
            "  /* why */ CoMmIt",
            "rollback",
            "rollback to savepoint a",
            "savepoint a",
            "release savepoint a",
        ],
    );
    check(
        Dialect::Postgres,
        ControlsTransaction,
        &[
            "start transaction isolation level serializable",
            "end",
            "abort",
            "prepare transaction 'x'",
            "commit prepared 'x'",
            "rollback prepared 'x'",
            "set transaction read only",
            "set local transaction isolation level serializable",
            "set session characteristics as transaction read only",
            "set autocommit = off",
            "set transaction_isolation = 'serializable'",
        ],
    );
    check(
        Dialect::MySql,
        ControlsTransaction,
        &[
            "start transaction read only",
            "set autocommit = 0",
            "SET AutoCommit=1",
            "set @@session.autocommit = 0",
            "set session `autocommit` = 0",
            "set sql_mode = '', autocommit = 0",
            "set transaction isolation level read committed",
            "set global transaction read only",
            "xa start 'x'",
            "xa commit 'x'",
            "/*!40101 set autocommit=0 */",
        ],
    );
    check(
        Dialect::Sqlite,
        ControlsTransaction,
        &["begin immediate", "end transaction", "release a"],
    );
}

#[test]
fn mysql_implicit_commits_are_known() {
    check(
        Dialect::MySql,
        CommitsFirst,
        &[
            "create table t (a int)",
            "create or replace view v as select 1",
            "create definer = `a`@`%` trigger x before insert on t for each row set @a = 1",
            "create procedure p() begin insert into t values (1); end",
            "CREATE INDEX i ON t (a)",
            "alter table t add b int",
            "drop table if exists t",
            "drop database d",
            "rename table a to b",
            "truncate t",
            "truncate table t",
            "create user u",
            "set password = 'x'",
            "set password for u = 'x'",
            "set default role r to u",
            "grant select on d.* to u",
            "revoke select on d.* from u",
            "analyze table t",
            "check table t",
            "optimize local table t",
            "repair table t",
            "cache index t in k",
            "load index into cache t",
            "load data infile 'f' into table t algorithm = bulk",
            "flush privileges",
            "reset binary logs and gtids",
            "lock tables t write",
            "unlock tables",
            "install plugin p soname 's'",
            "uninstall component 'c'",
            "import table from 'f'",
            "clone local data directory = 'd'",
            "restart",
            "change replication source to source_host = 'h'",
            "start replica",
            "stop replica",
            "stop group_replication",
        ],
    );
}

#[test]
fn mysql_statements_that_keep_the_transaction() {
    check(
        Dialect::MySql,
        MayWrite,
        &[
            "create temporary table t (a int)",
            "drop temporary table t",
            "drop prepare s",
            "deallocate prepare s",
            "execute s",
            "load data infile 'f' into table t",
            "begin not atomic insert into t values (1); end",
            "replace into t values (1)",
            "select * from t lock in share mode",
            "select * into outfile 'f' from t",
        ],
    );
}

#[test]
fn session_statements_open_nothing() {
    check(
        Dialect::Postgres,
        NothingToSave,
        &[
            "set search_path to public",
            "set session statement_timeout = 0",
            "set role reader",
            "set session authorization reader",
            "reset all",
            "show work_mem",
        ],
    );
    check(
        Dialect::MySql,
        NothingToSave,
        &[
            "use shop",
            "set names utf8mb4",
            "reset persist",
            "set global max_connections = 10",
            "set persist max_connections = 10",
            "set @@global.max_connections = 10",
            "set @a = 1",
            "set session sql_mode = 'GLOBAL'",
            "set role none",
            "show create table t",
            "show grants",
            "describe t",
        ],
    );
    check(
        Dialect::Sqlite,
        NothingToSave,
        &["attach database 'a.db' as a", "detach a"],
    );
    // Each lasts only as long as the transaction it is in.
    check(
        Dialect::Postgres,
        MayWrite,
        &["set local work_mem = '1MB'", "set constraints all deferred"],
    );
    check(Dialect::Postgres, MayWrite, &["set a = 1; delete from t"]);
    check(Dialect::MySql, MayWrite, &["use shop; delete from t"]);
}

#[test]
fn postgres_statements_refused_inside_a_transaction() {
    check(
        Dialect::Postgres,
        CannotRunInside,
        &[
            "vacuum",
            "VACUUM (ANALYZE, VERBOSE) t",
            "create database d",
            "drop database if exists d",
            "alter database d set tablespace s",
            "create tablespace s location '/x'",
            "drop tablespace s",
            "create index concurrently i on t (a)",
            "create unique index /* x */ concurrently if not exists i on t (a)",
            "drop index concurrently i",
            "reindex index concurrently i",
            "reindex (concurrently) table t",
            "reindex table t",
            "reindex database d",
            "cluster",
            "cluster (verbose)",
            "alter table p detach partition c concurrently",
            "alter system set work_mem = '1MB'",
            "create subscription s connection '' publication p",
            "alter subscription s refresh publication",
            "drop subscription s",
            "discard all",
        ],
    );
    check(
        Dialect::Postgres,
        MayWrite,
        &[
            "create index i on t (a)",
            "create index \"concurrently\" on t (a)",
            "drop index i",
            "create table concurrently_done (a int)",
            "alter database d set work_mem = '1MB'",
            "alter table p detach partition c",
            "refresh materialized view concurrently m",
            "discard temp",
            "analyze t",
            "truncate t",
            "create table t (a int)",
            "lock table t",
        ],
    );
}

#[test]
fn sqlite_pragmas_and_vacuum() {
    check(
        Dialect::Sqlite,
        CannotRunInside,
        &[
            "vacuum",
            "vacuum main into 'f'",
            "pragma foreign_keys = off",
            "PRAGMA foreign_keys(1)",
            "pragma main.journal_mode = wal",
            "pragma \"journal_mode\" = delete",
            "pragma synchronous = 0",
            "pragma temp_store = memory",
            "pragma wal_checkpoint",
            "pragma wal_checkpoint(truncate)",
        ],
    );
    check(
        Dialect::Sqlite,
        NothingToSave,
        &[
            "pragma foreign_keys",
            "pragma main.journal_mode",
            "pragma user_version",
            "pragma table_info(t)",
            "pragma main.index_list('t')",
            "pragma integrity_check",
            "pragma busy_timeout = 100",
            "pragma cache_size(-2000)",
        ],
    );
    check(
        Dialect::Sqlite,
        MayWrite,
        &[
            "pragma user_version = 1",
            "pragma application_id = 1",
            "pragma auto_vacuum = full",
            "pragma defer_foreign_keys = 1",
            "pragma optimize",
            "pragma incremental_vacuum",
            "pragma something_new",
            "pragma",
            "reindex",
            "analyze",
            "replace into t values (1)",
        ],
    );
}

#[test]
fn mysql_conditional_comments_cannot_hide_a_statement() {
    check(
        Dialect::MySql,
        CommitsFirst,
        &[
            "/*!40000 alter table t disable keys */",
            "/*! drop table t */",
            "/*M! create table t (a int) */",
        ],
    );
    check(
        Dialect::MySql,
        NothingToSave,
        &[
            "select /*!40001 sql_no_cache */ * from t",
            "/*!40101 set names utf8mb4 */",
        ],
    );
    check(
        Dialect::MySql,
        MayWrite,
        &[
            "/*!99999 set a = 1 */ delete from t",
            "/*!99999 commit */ delete from t",
            "select 1 /*! into outfile 'f' */",
            "select 1 /*M! , x from t for update */",
            "/*!99999 drop table t */ delete from t",
            "/*!99999 select */ truncate t",
            "/*!80000 truncate t */ select 1",
            "create /*!32312 temporary */ table t (a int)",
        ],
    );
}

#[test]
fn comments_and_quotes_of_each_dialect_do_not_fool_it() {
    check(
        Dialect::MySql,
        NothingToSave,
        &["# drop table t\nselect 1", "select `update` from t"],
    );
    check(Dialect::Postgres, NothingToSave, &["select $$ delete $$"]);
    check(
        Dialect::Postgres,
        MayWrite,
        &["/* /* */ select 1 */ delete from t"],
    );
    check(Dialect::Sqlite, NothingToSave, &["select [drop] from t"]);
}

#[test]
fn statements_from_the_splitter_keep_their_answer() {
    let script = "begin;\n-- save\ninsert into t values (1);\ncommit;";
    let effects: Vec<_> = split_statements(script, Dialect::Postgres)
        .iter()
        .map(|statement| transaction_effect(statement.text(script), Dialect::Postgres))
        .collect();

    assert_eq!(
        effects,
        [ControlsTransaction, MayWrite, ControlsTransaction]
    );
}

#[test]
fn truncated_and_odd_input_does_not_panic() {
    let whole = "  /*!50100 set @@x.autocommit = 'é' */ pragma main.`a` (\"b\"); $q$ /*M!1 [ \u{0}";
    for dialect in DIALECTS {
        for (end, _) in whole.char_indices() {
            let _ = transaction_effect(&whole[..end], dialect);
            let _ = transaction_effect(&whole[end..], dialect);
        }
        for sql in [
            "/*!", "/*!*/", "/*M!", "/*M!*/", "'", "\"", "`", "$$", "((((", ";;;", "set", "pragma",
            "pragma .", "alter", "create", "load", "reset", "begin ;",
        ] {
            let _ = transaction_effect(sql, dialect);
        }
    }
}
