use crate::{Dialect, SessionTrace, session_trace};

const BOTH: [Dialect; 2] = [Dialect::Postgres, Dialect::MySql];

fn assert_leaves(statements: &[&str], dialects: &[Dialect], expected: SessionTrace) {
    for statement in statements {
        for dialect in dialects {
            let found = session_trace(statement, *dialect);
            assert_eq!(found, expected, "{dialect:?}: {statement}");
        }
    }
}

#[test]
fn plain_statements_leave_nothing() {
    let plain = [
        "SELECT 1",
        "select count(*), max(created_at) from orders where id in (1, 2)",
        "WITH recent AS (SELECT * FROM orders) SELECT * FROM recent",
        "SELECT * FROM a WHERE EXISTS (SELECT 1 FROM b) AND note = 'set_config(1)'",
        "UPDATE orders SET total = round(total) WHERE id = 1",
        "DELETE FROM orders WHERE id = 1",
        "CREATE TABLE t (id int, name varchar(20))",
        "ALTER TABLE t ADD COLUMN c int",
        "DROP TABLE t",
        "TRUNCATE t",
        "BEGIN",
        "COMMIT",
        "ROLLBACK",
        "START TRANSACTION",
        "SHOW TABLES",
        "EXPLAIN SELECT 1",
        "-- a note\nSELECT 1",
    ];
    assert_leaves(&plain, &BOTH, SessionTrace::Nothing);
    let mysql = ["SELECT @@version", "SELECT DATABASE()"];
    assert_leaves(&mysql, &[Dialect::MySql], SessionTrace::Nothing);
    let postgres = ["SELECT relname FROM pg_catalog.pg_class"];
    assert_leaves(&postgres, &[Dialect::Postgres], SessionTrace::Nothing);
}

#[test]
fn an_insert_leaves_only_its_key() {
    let inserts = [
        "INSERT INTO t VALUES (1)",
        "INSERT INTO t (a, b) VALUES (1, now())",
        "INSERT INTO t (a) SELECT count(*) FROM u",
    ];
    assert_leaves(&inserts, &BOTH, SessionTrace::LastKey);
}

#[test]
fn what_changes_the_next_statement_is_kept() {
    let both = [
        "SET search_path = tenant",
        "CREATE TEMPORARY TABLE t (id int)",
        "PREPARE p FROM 'SELECT 1'",
        "CALL do_it()",
        "SELECT my_function(1)",
        "INSERT INTO t VALUES (my_function())",
        "SOMETHING new",
        "",
    ];
    assert_leaves(&both, &BOTH, SessionTrace::Settings);
    let postgres = [
        "SELECT set_config('a.b', '1', false)",
        "SELECT pg_advisory_lock(1)",
        "SELECT \"my_function\"(1)",
        "SELECT * INTO TEMP t FROM u",
        "CREATE TEMP TABLE t AS SELECT 1",
        "LISTEN channel",
        "DECLARE c CURSOR WITH HOLD FOR SELECT 1",
        "DISCARD ALL",
        "DO $$ BEGIN END $$",
        "LOAD 'auto_explain'",
        "WITH added AS (INSERT INTO t VALUES (1) RETURNING id) SELECT * FROM added",
        "SELECT nextval('s')",
    ];
    assert_leaves(&postgres, &[Dialect::Postgres], SessionTrace::Settings);
    let mysql = [
        "USE other",
        "SELECT @a := 1",
        "SELECT id INTO @a FROM t",
        "UPDATE t SET n = (@a := @a + 1)",
        "SELECT GET_LOCK('a', 1)",
        "LOCK TABLES t WRITE",
        "UPDATE t SET n = LAST_INSERT_ID(n + 1)",
        "SELECT 1 /*!80000 , set_something() */",
        "HANDLER t OPEN",
    ];
    assert_leaves(&mysql, &[Dialect::MySql], SessionTrace::Settings);
}

#[test]
fn a_session_keeps_the_highest() {
    assert!(SessionTrace::Settings > SessionTrace::LastKey);
    assert!(SessionTrace::LastKey > SessionTrace::Nothing);
}
