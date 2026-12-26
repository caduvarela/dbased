use crate::*;
use Dialect::{MySql, Postgres, Sqlite};

fn rereads(statement: &str) -> bool {
    let mut tracker = SearchPathTracker::default();
    tracker.observe(statement, Postgres, true) == Some(SearchPathChange::Reread)
}

#[test]
fn postgres_statements_that_move_the_path() {
    for statement in [
        "set search_path to a, b",
        "SET LOCAL search_path = a",
        "set session search_path = 'a'",
        "reset search_path",
        "set schema 'a'",
        "set local schema 'a'",
        "set role admin",
        "set session authorization admin",
        "reset role",
        "reset session authorization",
        "reset all",
        "discard all",
        "select set_config('search_path', 'a', false)",
        "alter role me set search_path = a",
        "do $$ begin set search_path = a; end $$",
        "-- c\nSET Search_Path TO a",
    ] {
        assert!(rereads(statement), "{statement}");
    }
}

#[test]
fn other_statements_leave_the_path_alone() {
    for statement in [
        "select 1",
        "show search_path",
        "set statement_timeout = 0",
        "set transaction isolation level serializable",
        "discard temp",
        "reset statement_timeout",
        "select schema from t",
        "-- set search_path to a\nselect 1",
        "commit",
        "rollback",
        "",
    ] {
        assert!(!rereads(statement), "{statement}");
    }
}

#[test]
fn the_end_of_a_transaction_after_a_set_reads_again() {
    for ending in [
        "commit",
        "end",
        "rollback",
        "abort",
        "prepare transaction 'x'",
    ] {
        let mut tracker = SearchPathTracker::default();
        tracker.observe("set local search_path = a", Postgres, true);

        let first = tracker.observe(ending, Postgres, true);
        let second = tracker.observe(ending, Postgres, true);

        assert_eq!(first, Some(SearchPathChange::Reread), "{ending}");
        assert_eq!(second, None, "{ending}");
    }
}

#[test]
fn rolling_back_to_a_savepoint_keeps_watching() {
    let mut tracker = SearchPathTracker::default();
    tracker.observe("set search_path = a", Postgres, true);

    let to_savepoint = tracker.observe("rollback to savepoint s", Postgres, true);
    let commit = tracker.observe("commit", Postgres, true);

    assert_eq!(to_savepoint, Some(SearchPathChange::Reread));
    assert_eq!(commit, Some(SearchPathChange::Reread));
}

#[test]
fn a_closed_session_forgets_its_transaction() {
    let mut tracker = SearchPathTracker::default();
    tracker.observe("set search_path = a", Postgres, true);

    tracker.session_ended();

    assert_eq!(tracker.observe("commit", Postgres, true), None);
}

#[test]
fn mysql_use_names_the_database() {
    let mut tracker = SearchPathTracker::default();
    let used = |name: &str| Some(SearchPathChange::Use(name.to_owned()));

    assert_eq!(tracker.observe("use shop", MySql, true), used("shop"));
    assert_eq!(tracker.observe("USE `My``Db`;", MySql, true), used("My`Db"));
    assert_eq!(tracker.observe("use shop", MySql, false), None);
    assert_eq!(tracker.observe("select 1", MySql, true), None);
    assert_eq!(tracker.observe("use", MySql, true), None);
    assert_eq!(tracker.observe("use shop", Postgres, true), None);
    assert_eq!(tracker.observe("use shop", Sqlite, true), None);
}
