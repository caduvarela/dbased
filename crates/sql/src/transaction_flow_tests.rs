use crate::{
    Boundary, Dialect, Opens, Pending, commits_unasked, opens_transaction, saved_unasked,
    transaction_boundary, waits_to_be_saved,
};

const DIALECTS: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

#[test]
fn off_opens_nothing_smart_opens_for_writes_and_manual_for_anything_that_fits() {
    for dialect in DIALECTS {
        for (statement, writes, anything) in [
            ("SELECT 1", false, true),
            ("UPDATE t SET a = 1", true, true),
            ("BEGIN", false, false),
            ("ROLLBACK", false, false),
        ] {
            assert!(!opens_transaction(statement, dialect, Opens::Never));
            let smart = opens_transaction(statement, dialect, Opens::Writes);
            assert_eq!(smart, writes, "{dialect:?} {statement}");
            let manual = opens_transaction(statement, dialect, Opens::Anything);
            assert_eq!(manual, anything, "{dialect:?} {statement}");
        }
    }
    assert!(!opens_transaction(
        "VACUUM",
        Dialect::Postgres,
        Opens::Anything
    ));
    assert!(!opens_transaction(
        "CREATE TABLE t (a int)",
        Dialect::MySql,
        Opens::Anything
    ));
    assert!(opens_transaction(
        "CREATE TABLE t (a int)",
        Dialect::Postgres,
        Opens::Writes
    ));
}

#[test]
fn smart_counts_what_may_write_and_manual_everything_but_transaction_control() {
    for dialect in DIALECTS {
        assert!(!waits_to_be_saved("SELECT 1", dialect, Opens::Writes));
        assert!(!waits_to_be_saved("SELECT 1", dialect, Opens::Never));
        assert!(waits_to_be_saved("SELECT 1", dialect, Opens::Anything));
        assert!(waits_to_be_saved("DELETE FROM t", dialect, Opens::Never));
        assert!(!waits_to_be_saved("SAVEPOINT s", dialect, Opens::Anything));
    }
}

#[test]
fn typed_transaction_statements_are_boundaries() {
    for dialect in DIALECTS {
        for (statement, boundary) in [
            ("begin", Some(Boundary::Begins)),
            ("-- why\nBEGIN;", Some(Boundary::Begins)),
            ("COMMIT", Some(Boundary::Ends)),
            ("rollback work", Some(Boundary::Ends)),
            ("ROLLBACK TO SAVEPOINT s", None),
            ("SELECT 1", None),
        ] {
            let found = transaction_boundary(statement, dialect);
            assert_eq!(found, boundary, "{dialect:?} {statement}");
        }
    }
    let chained = transaction_boundary("COMMIT AND CHAIN", Dialect::Postgres);
    assert_eq!(chained, Some(Boundary::Chains));
    let unchained = transaction_boundary("COMMIT AND NO CHAIN", Dialect::Postgres);
    assert_eq!(unchained, Some(Boundary::Ends));
}

#[test]
fn only_mysql_saves_unasked() {
    for statement in ["CREATE TABLE t (a int)", "BEGIN", "start transaction"] {
        assert!(commits_unasked(statement, Dialect::MySql), "{statement}");
        assert!(
            !commits_unasked(statement, Dialect::Postgres),
            "{statement}"
        );
        assert!(!commits_unasked(statement, Dialect::Sqlite), "{statement}");
    }
    for statement in ["COMMIT", "SET autocommit = 1", "UPDATE t SET a = 1"] {
        assert!(!commits_unasked(statement, Dialect::MySql), "{statement}");
    }
}

#[test]
fn the_question_counts_what_is_waiting_when_the_commit_would_happen() {
    let waiting = Pending {
        open: true,
        statements: 3,
    };
    let ask = |statements: &[&str], opens, pending| {
        saved_unasked(statements.iter().copied(), Dialect::MySql, opens, pending)
    };
    let ddl = "DROP TABLE t";
    assert_eq!(ask(&[ddl], Opens::Writes, waiting), Some(3));
    assert_eq!(ask(&[ddl], Opens::Writes, Pending::default()), None);
    let script = ["UPDATE t SET a = 1", "SELECT 1", ddl];
    assert_eq!(ask(&script, Opens::Writes, Pending::default()), Some(1));
    assert_eq!(ask(&script, Opens::Anything, Pending::default()), Some(2));
    assert_eq!(ask(&script, Opens::Never, Pending::default()), None);
    // The user's own commit saves first, so nothing is left to ask about.
    assert_eq!(ask(&["COMMIT", ddl], Opens::Writes, waiting), None);
    assert_eq!(ask(&["ROLLBACK", ddl], Opens::Writes, waiting), None);
    assert_eq!(ask(&["SELECT 1"], Opens::Writes, waiting), None);
}
