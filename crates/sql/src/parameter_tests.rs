//! The rows of the table in docs/PROJECT.md 29.1, then places, refusals and `bind`.

use crate::tests::params;
use crate::*;
use Dialect::{MySql, Postgres, Sqlite};
use MarkerPlace as Place;

const ALL: [Dialect; 3] = [Postgres, MySql, Sqlite];

fn names(statement: &str, dialect: Dialect) -> Vec<&str> {
    parameters_in(statement, dialect)
        .iter()
        .map(|marker| marker.name(statement))
        .collect()
}

#[track_caller]
fn assert_names(statement: &str, dialects: &[Dialect], expected: &[&str]) {
    for &dialect in dialects {
        assert_eq!(
            names(statement, dialect),
            expected,
            "{dialect:?}: {statement}"
        );
    }
}

#[track_caller]
fn assert_none(dialects: &[Dialect], statements: &[&str]) {
    for statement in statements {
        assert_names(statement, dialects, &[]);
    }
}

#[test]
fn a_name_after_a_colon_is_a_parameter() {
    assert_names(
        "select :id, :Id, :_a1, :id",
        &ALL,
        &[":id", ":Id", ":_a1", ":id"],
    );
    assert_names("select :preço, :ação", &ALL, &[":preço", ":ação"]);
    assert_names("select * from t where a=:a and b<:b", &ALL, &[":a", ":b"]);
    assert_none(&ALL, &["select :1", "select : a", "select :", "select 1"]);
}

#[test]
fn sqlite_also_takes_at_and_dollar() {
    assert_names("select @a, $b, :c", &[Sqlite], &["@a", "$b", ":c"]);
    assert_names("select @a, $b, :c", &[Postgres, MySql], &[":c"]);
}

#[test]
fn text_in_strings_names_and_comments_is_left_alone() {
    assert_none(
        &ALL,
        &[
            "select '10:30', 'a:b', ' :x '",
            "select \"col :x\"",
            "select 1 -- :x",
            "select /* :x */ 1",
            "select 'it''s :x'",
        ],
    );
    assert_none(&[Postgres], &["select $$ :x $$, $t$ :y $t$, E'\\' :z'"]);
    assert_none(
        &[MySql],
        &[
            "select `a :x`, \" \\\" :y\", '\\' :z' # :w",
            "select /*! :x */ 1",
            "select /*M! :x */ 1",
        ],
    );
    assert_none(&[Sqlite], &["select [a :x], `b :y`"]);
}

#[test]
fn unclosed_text_hides_the_rest() {
    assert_none(
        &ALL,
        &["select ' :x", "select /* :x", "select \" :x", "-- :x"],
    );
    assert_none(&[Postgres], &["select $$ :x", "select $tag$ :x $other$"]);
    assert_none(&[MySql], &["select ` :x", "select '\\' :x", "/*! :x"]);
    assert_none(&[Sqlite], &["select [ :x"]);
}

#[test]
fn casts_assignments_and_user_variables_are_not_parameters() {
    assert_none(&ALL, &["select a::int, b :: text", "set x := 1"]);
    assert_none(&[MySql], &["select @v := 1, @name"]);
    assert_names("select :d::date", &[Postgres, MySql], &[":d"]);
}

#[test]
fn a_colon_in_a_slice_separates_its_bounds() {
    assert_none(
        &[Postgres],
        &[
            "select a[1:n], b[:n], c[n:]",
            "select a[x:y]",
            "select (a)[1 :n]",
            "select a[1][:n]",
            "select a[ :n ]",
            "select ARRAY[1,2][:n]",
        ],
    );
    assert_names("select a[:(:n)]", &[Postgres], &[":n"]);
    assert_names("select a[least(:n, 3):4], :x", &[Postgres], &[":n", ":x"]);
    assert_names("select a[(1) : n], :x", &[Postgres], &[":x"]);
}

#[test]
fn arrays_hold_values() {
    for statement in [
        "select ARRAY[:a, :b]",
        "select array [ :a , :b ]",
        "select ARRAY /* c */ [:a, :b]",
        "select ARRAY[[:a], [:b]]",
        "select ARRAY[coalesce(:a, 1), :b]",
        "select ARRAY[x[1:n], :a, :b]",
    ] {
        assert_names(statement, &[Postgres], &[":a", ":b"]);
    }
}

#[test]
fn a_colon_that_touches_a_value_is_not_a_parameter() {
    let touching = [
        "select JSON_OBJECT('a':x)",
        "select 1:x",
        "select a:x",
        "select (a):x",
        "select f():x",
        "select :a:b from t where 1",
    ];
    for statement in &touching[..5] {
        assert_none(&[Postgres, MySql], &[statement]);
    }
    assert_names(touching[5], &[Postgres, MySql], &[":a"]);
    assert_none(
        &[MySql],
        &[
            "l:loop select 1; end loop",
            "`l`:loop leave `l`; end loop",
            "select \"k\":v",
            "label1:begin end",
        ],
    );
    // @NOTE: SQLite itself reads a variable there, and would take NULL for it unasked.
    assert_names("select:a", &[Sqlite], &[":a"]);
}

#[test]
fn question_marks_and_numbers_go_as_typed() {
    assert_none(
        &ALL,
        &[
            "select ?, ?1",
            "select $1",
            "select a ?| b, a ?& c, a ? 'k'",
        ],
    );
    assert_eq!(params("select :a", Postgres), [":a"]);
}

#[test]
fn a_stored_body_has_no_parameters() {
    let routines = [
        "create function f() returns int return :x",
        "CREATE OR REPLACE FUNCTION f() RETURNS int LANGUAGE sql BEGIN ATOMIC select :x; END",
        "create procedure p() select :x",
        "create definer=`root`@`%` procedure p() select :x",
        "CREATE DEFINER = CURRENT_USER() SQL SECURITY INVOKER FUNCTION f() RETURNS INT RETURN :x",
        "create trigger t before insert on a for each row set new.b = :x",
        "create temp trigger t after delete on a begin select :x; end",
        "create constraint trigger t after insert on a when (:x) execute function f()",
        "create event e on schedule every 1 day do delete from t where id = :x",
        "-- note\ncreate or replace aggregate function f() returns int return :x",
    ];
    assert_none(&ALL, &routines);
    assert_names("create table event (a int default :x)", &ALL, &[":x"]);
    assert_names("insert into trigger_log values (:x)", &ALL, &[":x"]);
    assert_names("select trigger from function where a = :x", &ALL, &[":x"]);
}

#[track_caller]
fn assert_places(statement: &str, expected: &[MarkerPlace]) {
    for dialect in ALL {
        let places: Vec<MarkerPlace> = parameters_in(statement, dialect)
            .iter()
            .map(|marker| marker.place)
            .collect();
        assert_eq!(places, expected, "{dialect:?}: {statement}");
    }
}

#[test]
fn each_marker_says_where_it_is() {
    assert_places("select * from t where id = :a", &[Place::Value]);
    assert_places("select * from t where id in (:a)", &[Place::List]);
    assert_places("select * from t where id NOT IN ( :a )", &[Place::List]);
    assert_places(
        "select * from t where id in (:a, :b)",
        &[Place::Value, Place::Value],
    );
    assert_places("select f((:a)), :b in (1)", &[Place::Value, Place::Value]);
    assert_places("select 1 limit :n offset :o", &[Place::Limit, Place::Limit]);
    assert_places("select 1 limit :o, :n", &[Place::Limit, Place::Limit]);
    assert_places("select 1 limit 5, :n", &[Place::Limit]);
    assert_places("select 1 order by :c", &[Place::Name]);
    assert_places("select 1 group by :c", &[Place::Name]);
    assert_places("select * from :t join :u on 1", &[Place::Name, Place::Name]);
    assert_places("insert into :t values (1)", &[Place::Name]);
    assert_places("update :t set a = 1", &[Place::Name]);
    assert_places("select a is distinct from :x", &[Place::Value]);
    assert_places(
        "select 1 where :x is null or id = :x",
        &[Place::NullTest, Place::Value],
    );
    assert_places(
        "select 1 where (:x IS NOT NULL) and :y isnull",
        &[Place::NullTest, Place::NullTest],
    );
    assert_places("select 1 where a = :x is null", &[Place::Value]);
    assert_places("select 1 where :x is true", &[Place::Value]);
}

#[test]
fn some_statements_take_no_values() {
    let none = |statement, dialect| assert_eq!(value_refusal(statement, dialect), None);
    let refused = |statement, dialect| {
        assert_eq!(
            value_refusal(statement, dialect),
            Some(ValueRefusal::Statement),
            "{dialect:?}: {statement}"
        );
    };
    for dialect in ALL {
        refused("create view v as select :x", dialect);
        refused("CREATE OR REPLACE VIEW v AS SELECT :x", dialect);
        none("select :x", dialect);
        none("delete from t where id = :x", dialect);
        none("create table t as select :x", dialect);
        none("explain select :x", dialect);
    }
    refused("create materialized view v as select :x", Postgres);
    refused("set search_path = :x", Postgres);
    refused("alter role bob password :x", Postgres);
    refused("create user bob with encrypted password :x", Postgres);
    refused("alter view v as select :x", MySql);
    none("set @a = :x", MySql);
    none("alter role bob set work_mem = 1", Postgres);
    none("update users set password = :x", Postgres);
}

#[test]
fn mysql_counts_of_the_statement_before_take_no_values() {
    for statement in [
        "select row_count(), :x",
        "select FOUND_ROWS () where :x",
        "select @@warning_count, :x",
        "select @@session.error_count, :x",
    ] {
        assert_eq!(
            value_refusal(statement, MySql),
            Some(ValueRefusal::ReadsStatementBefore),
            "{statement}"
        );
        assert_eq!(value_refusal(statement, Postgres), None, "{statement}");
    }
    assert_eq!(
        value_refusal("select row_count, warning_count from t", MySql),
        None
    );
}

fn bound(statement: &str, dialect: Dialect, counts: &[(&str, usize)]) -> Result<Bound, BindError> {
    bind(statement, dialect, |name| {
        counts
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, count)| *count)
    })
}

fn slots(bound: &Bound) -> Vec<(&str, usize, bool)> {
    bound
        .values
        .iter()
        .map(|slot| (slot.name.as_str(), slot.item, slot.null_test))
        .collect()
}

#[test]
fn a_name_used_twice_shares_a_number_except_on_mysql() {
    let statement = "select :a, :b, :a";
    let counts = [(":a", 1), (":b", 1)];
    let postgres = bound(statement, Postgres, &counts).unwrap();
    assert_eq!(postgres.sql, "select $1, $2, $1");
    assert_eq!(slots(&postgres), [(":a", 0, false), (":b", 0, false)]);
    let sqlite = bound(statement, Sqlite, &counts).unwrap();
    assert_eq!(sqlite.sql, "select ?1, ?2, ?1");
    assert_eq!(sqlite.values, postgres.values);
    let mysql = bound(statement, MySql, &counts).unwrap();
    assert_eq!(mysql.sql, "select ?, ?, ?");
    assert_eq!(
        slots(&mysql),
        [(":a", 0, false), (":b", 0, false), (":a", 0, false)]
    );
}

#[test]
fn a_list_gets_a_marker_for_each_value() {
    let statement = "select 1 where a in (:ids) and b in (:ids) and c = :c";
    let counts = [(":ids", 3), (":c", 1)];
    let postgres = bound(statement, Postgres, &counts).unwrap();
    assert_eq!(
        postgres.sql,
        "select 1 where a in ($1, $2, $3) and b in ($1, $2, $3) and c = $4"
    );
    assert_eq!(postgres.values.len(), 4);
    let mysql = bound(statement, MySql, &counts).unwrap();
    assert_eq!(
        mysql.sql,
        "select 1 where a in (?, ?, ?) and b in (?, ?, ?) and c = ?"
    );
    assert_eq!(mysql.values.len(), 7);
    let sqlite = bound(statement, Sqlite, &counts).unwrap();
    assert!(sqlite.sql.contains("in (?1, ?2, ?3)"));
}

#[test]
fn a_null_test_has_its_own_number_on_postgres() {
    let statement = "select 1 where :x is null or id = :x or b = :x";
    let postgres = bound(statement, Postgres, &[(":x", 1)]).unwrap();
    assert_eq!(
        postgres.sql,
        "select 1 where $1 is null or id = $2 or b = $2"
    );
    assert_eq!(slots(&postgres), [(":x", 0, true), (":x", 0, false)]);
    let sqlite = bound(statement, Sqlite, &[(":x", 1)]).unwrap();
    assert_eq!(sqlite.sql, "select 1 where ?1 is null or id = ?1 or b = ?1");

    let optional = "select 1 where :ids is null or id in (:ids)";
    let postgres = bound(optional, Postgres, &[(":ids", 2)]).unwrap();
    assert_eq!(postgres.sql, "select 1 where $1 is null or id in ($2, $3)");
    let mysql = bound(optional, MySql, &[(":ids", 2)]).unwrap();
    assert_eq!(mysql.sql, "select 1 where ? is null or id in (?, ?)");
    assert_eq!(mysql.values.len(), 3);
    let sqlite = bound(optional, Sqlite, &[(":ids", 2)]).unwrap();
    assert_eq!(sqlite.sql, "select 1 where ?1 is null or id in (?1, ?2)");
    assert_eq!(sqlite.values.len(), 2);
}

#[test]
fn nothing_but_the_markers_changes() {
    let statement = "-- é :no\nselect ':no', :año,\r\n  :b -- :no";
    let result = bound(statement, Postgres, &[(":año", 1), (":b", 1)]).unwrap();
    assert_eq!(result.sql, "-- é :no\nselect ':no', $1,\r\n  $2 -- :no");
    let untouched = "select '?' , a::int from t";
    let result = bound(untouched, MySql, &[]).unwrap();
    assert_eq!(result.sql, untouched);
    assert!(result.values.is_empty());
}

#[test]
fn a_statement_that_cannot_be_bound_says_why() {
    let name = |name: &str| name.to_owned();
    for dialect in ALL {
        assert_eq!(
            bound("select :a, :b", dialect, &[(":a", 1)]),
            Err(BindError::Missing { name: name(":b") })
        );
        assert_eq!(
            bound("select 1 where a in (:a)", dialect, &[(":a", 0)]),
            Err(BindError::EmptyList { name: name(":a") })
        );
        assert_eq!(
            bound("select 1 where a = :a", dialect, &[(":a", 2)]),
            Err(BindError::OneValueOnly { name: name(":a") })
        );
        assert_eq!(
            bound("select 1 where a in (:a)", dialect, &[(":a", usize::MAX)]),
            Err(BindError::TooManyValues { name: name(":a") })
        );
    }
    let mixed = |statement, dialect| bound(statement, dialect, &[(":a", 1)]);
    let expect = |marker| Err(BindError::MixedMarkers { marker });
    assert_eq!(mixed("select $1, :a", Postgres), expect(name("$1")));
    assert_eq!(mixed("select ?1, :a", Sqlite), expect(name("?1")));
    assert_eq!(mixed("select $1, :a", Sqlite), expect(name("$1")));
    assert_eq!(mixed("select ?, :a", Sqlite), expect(name("?")));
    assert_eq!(mixed("select ?, :a", MySql), expect(name("?")));
    assert!(mixed("select d ? 'k', :a", Postgres).is_ok());
    assert_eq!(mixed_marker("select $1", Postgres), None);
    assert!(mixed_marker("select $1, :a", Postgres).is_some());
}

#[test]
fn the_ceiling_counts_all_values_together() {
    let statement = "select 1 where a in (:a) or b in (:b)";
    let counts = [(":a", 20_000), (":b", 20_000)];
    assert!(bound(statement, Postgres, &counts).is_ok());
    assert_eq!(
        bound(statement, Sqlite, &counts),
        Err(BindError::TooManyValues {
            name: ":b".to_owned()
        })
    );
}

#[test]
fn error_positions_go_back_to_the_text_as_typed() {
    let statement = "select é, :customer_id, x from :t";
    let result = bound(statement, Postgres, &[(":customer_id", 1), (":t", 1)]).unwrap();
    assert_eq!(result.sql, "select é, $1, x from $2");
    let typed = |sent: &str| {
        let position = result.sql.chars().count()
            - result.sql[result.sql.find(sent).unwrap()..].chars().count();
        result.positions.typed_position(position as u32 + 1)
    };
    let expected = |text: &str| {
        let byte = statement.find(text).unwrap();
        statement[..byte].chars().count() as u32 + 1
    };
    assert_eq!(typed("select"), 1);
    assert_eq!(typed("é"), expected("é"));
    assert_eq!(typed("$1"), expected(":customer_id"));
    assert_eq!(typed("1,"), expected(":customer_id"));
    assert_eq!(typed(", x"), expected(", x"));
    assert_eq!(typed("from"), expected("from"));
    assert_eq!(typed("$2"), expected(":t"));
    let end = result.sql.chars().count() as u32 + 1;
    assert_eq!(
        result.positions.typed_position(end),
        statement.chars().count() as u32 + 1
    );
    assert_eq!(result.positions.typed_position(0), 0);
}

#[test]
fn hostile_and_very_long_text_is_handled() {
    let brackets = format!("select {}:x{}", "[".repeat(200_000), "]".repeat(200_000));
    let parens = format!("select a[{}:x{}]", "(".repeat(200_000), ")".repeat(100));
    let many = format!("select {}1", ":a, ".repeat(50_000));
    let script = "select a, b from t where c = 'd:e';\n".repeat(5_000);
    for dialect in ALL {
        parameters_in(&brackets, dialect);
        parameters_in(&parens, dialect);
        assert!(parameters_in(&script, dialect).is_empty());
        let result = bound(&many, dialect, &[(":a", 1)]).unwrap();
        assert!(result.positions.typed_position(10) > 0);
    }
    for statement in [":", "::", ":=", "]:a", ")]]:a", "[", "[:", ":é", "é:a"] {
        for dialect in ALL {
            parameters_in(statement, dialect);
            value_refusal(statement, dialect);
        }
    }
}

#[test]
fn every_prefix_binds_without_a_panic() {
    let text = "select :a, x[1:n], ARRAY[:é] from t where i in (:ids) -- ':x\n/* $$ */ ':y";
    for end in (0..=text.len()).filter(|&end| text.is_char_boundary(end)) {
        for dialect in ALL {
            let _ = bound(&text[..end], dialect, &[(":a", 1), (":é", 1), (":ids", 2)]);
        }
    }
}

#[test]
fn an_editor_colors_the_names_of_the_whole_script() {
    let script = "select :a, '1:b', c::int; -- :d\nupdate t set e = :f where g > :g_1;";
    for dialect in ALL {
        let found: Vec<&str> = named_markers(script, dialect)
            .iter()
            .map(|span| span.text(script))
            .collect();
        assert_eq!(found, [":a", ":f", ":g_1"], "{dialect:?}");
    }
    assert!(named_markers("select a from b", Postgres).is_empty());
}
