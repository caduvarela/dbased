//! The default style, one readable pair a construct.

use super::river_tests::assert_every_style;
use super::{FormatError, OffsetMap, format_selection, format_sql, format_sql_with};
use crate::indentation::Indentation;
use crate::token::Dialect;

fn check(dialect: Dialect, input: &str, expected: &str) {
    let formatted = format_sql(input, dialect);
    assert_eq!(formatted.as_deref(), Ok(expected), "input: {input}");
    let again = format_sql(expected, dialect);
    assert_eq!(again.as_deref(), Ok(expected), "not stable: {input}");
    assert_every_style(input, dialect);
}

fn postgres(input: &str, expected: &str) {
    check(Dialect::Postgres, input, expected);
}

fn mysql(input: &str, expected: &str) {
    check(Dialect::MySql, input, expected);
}

#[test]
fn clauses_go_one_a_line() {
    postgres(
        "select id, name from users where active order by name desc limit 10 offset 20;",
        "SELECT id, name\nFROM users\nWHERE active\nORDER BY name DESC\nLIMIT 10\nOFFSET 20;",
    );
}

#[test]
fn joins_and_conditions_break_before_and_or() {
    postgres(
        "select * from users u left join orders o on o.user_id = u.id and o.total > 0 \
         where u.age between 18 and 30 and u.active = true or u.vip",
        "SELECT *\nFROM users u\nLEFT JOIN orders o ON o.user_id = u.id\n    AND o.total > 0\n\
         WHERE u.age BETWEEN 18 AND 30\n    AND u.active = TRUE\n    OR u.vip",
    );
}

#[test]
fn a_list_that_does_not_fit_takes_a_line_an_item() {
    postgres(
        "select u.identifier, u.first_name, u.last_name, u.email_address, u.creation_timestamp, \
         u.deletion_timestamp from users u",
        "SELECT\n    u.identifier,\n    u.first_name,\n    u.last_name,\n    u.email_address,\n    \
         u.creation_timestamp,\n    u.deletion_timestamp\nFROM users u",
    );
}

#[test]
fn subqueries_and_common_table_expressions_are_indented() {
    postgres(
        "with recent as (select * from orders where total > 1) select count(*) from recent \
         where id in (select id from other)",
        "WITH recent AS (\n    SELECT *\n    FROM orders\n    WHERE total > 1\n)\n\
         SELECT count(*)\nFROM recent\nWHERE id IN (\n    SELECT id\n    FROM other\n)",
    );
}

#[test]
fn set_operations_stand_between_their_queries() {
    postgres(
        "select a from t union all select b from v except select 1",
        "SELECT a\nFROM t\nUNION ALL\nSELECT b\nFROM v\nEXCEPT\nSELECT 1",
    );
}

#[test]
fn case_breaks_only_when_it_does_not_fit() {
    postgres(
        "select case when a then 1 else 2 end from t",
        "SELECT CASE WHEN a THEN 1 ELSE 2 END\nFROM t",
    );
    postgres(
        "select case when amount > 1000 then 'a large order' when amount > 100 then 'a medium one' \
         else 'small' end as size from t",
        "SELECT CASE\n    WHEN amount > 1000 THEN 'a large order'\n    \
         WHEN amount > 100 THEN 'a medium one'\n    ELSE 'small'\nEND AS size\nFROM t",
    );
}

#[test]
fn window_functions_casts_json_arrays_and_signs() {
    postgres(
        "select row_number() over (partition by a order by b desc), data->>'name', x::int, \
         array[1,2], -1, a - -1, b=-2 from t",
        "SELECT\n    row_number() OVER (PARTITION BY a ORDER BY b DESC),\n    data->>'name',\n    \
         x::int,\n    array[1, 2],\n    -1,\n    a - -1,\n    b = -2\nFROM t",
    );
}

#[test]
fn operators_the_scanner_does_not_know_stay_whole() {
    postgres(
        "select a<->b, c !~~ d, e@?f, g<#>h from t",
        "SELECT a<->b, c !~~ d, e@?f, g<#>h\nFROM t",
    );
}

#[test]
fn data_changes() {
    postgres(
        "insert into t (a, b) values ($1, :b) on conflict (a) do update set b = excluded.b \
         where t.b is distinct from excluded.b returning id",
        "INSERT INTO t (a, b)\nVALUES ($1, :b)\nON CONFLICT (a)\nDO UPDATE SET b = excluded.b\n\
         WHERE t.b IS DISTINCT FROM excluded.b\nRETURNING id",
    );
    postgres(
        "update users set name = 'x', seen = now() where id = 1; delete from users where id = 2;",
        "UPDATE users\nSET name = 'x', seen = now()\nWHERE id = 1;\n\nDELETE FROM users\n\
         WHERE id = 2;",
    );
}

#[test]
fn mysql_upsert_comments_and_quoting() {
    mysql(
        "insert ignore into `T`(a) values (?) on duplicate key update a=values(a) # why",
        "INSERT IGNORE INTO `T`(a)\nVALUES (?)\nON DUPLICATE KEY UPDATE a = VALUES(a) # why",
    );
    mysql(
        "select /*+ MAX_EXECUTION_TIME(5) */ count(*), @@version, @total from Users",
        "SELECT /*+ MAX_EXECUTION_TIME(5) */ count(*), @@version, @total\nFROM Users",
    );
}

#[test]
fn sqlite_markers_and_bracketed_names() {
    check(
        Dialect::Sqlite,
        "insert or replace into [Order Items] values (?1, @b, $c, x'0F')",
        "INSERT OR REPLACE INTO [Order Items]\nVALUES (?1, @b, $c, x'0F')",
    );
}

#[test]
fn create_table_takes_a_line_a_column() {
    postgres(
        "create table if not exists users (id serial primary key, name varchar(80) not null \
         default '', team int references teams(id) on delete cascade, unique (name, team))",
        "CREATE TABLE IF NOT EXISTS users (\n    id serial PRIMARY KEY,\n    \
         name varchar(80) NOT NULL DEFAULT '',\n    \
         team int REFERENCES teams(id) ON DELETE CASCADE,\n    UNIQUE (name, team)\n)",
    );
    postgres("create view v as select 1", "CREATE VIEW v AS\nSELECT 1");
}

#[test]
fn words_used_as_names_keep_their_case() {
    mysql(
        "select t.order, x as end, offset, status from Action",
        "SELECT t.order, x AS end, offset, status\nFROM Action",
    );
}

#[test]
fn comments_stay_on_their_lines() {
    postgres(
        "-- report\nselect id, -- key\nname /* shown */ from t where a -- one\nand b\n\
         -- sorted\norder by 1; -- done",
        "-- report\nSELECT\n    id, -- key\n    name /* shown */\nFROM t\nWHERE a -- one\n    \
         AND b\n-- sorted\nORDER BY 1; -- done",
    );
    postgres("select 1 -- a\n;", "SELECT 1 -- a\n;");
    postgres("-- only\n;", "-- only\n;");
}

#[test]
fn statements_are_one_blank_line_apart() {
    postgres(
        "select 1;select 2;\n\n\n\n-- next\nselect 3\n\nupdate t set a = 1",
        "SELECT 1;\n\nSELECT 2;\n\n-- next\nSELECT 3\n\nUPDATE t\nSET a = 1",
    );
}

#[test]
fn strings_joined_across_lines_stay_on_two() {
    postgres("select 'a'\n'b'", "SELECT 'a'\n'b'");
}

#[test]
fn a_fragment_of_a_statement_formats() {
    postgres("a = 1 and b = 2", "a = 1\n    AND b = 2");
    postgres("id, name, count (*)", "id, name, count (*)");
    postgres("where x in (1,2)\n", "WHERE x IN (1, 2)\n");
}

#[test]
fn crlf_input_gives_crlf_output() {
    postgres(
        "select a, -- x\r\nb from t;\r\nselect 2;\r\n",
        "SELECT\r\n    a, -- x\r\n    b\r\nFROM t;\r\n\r\nSELECT 2;\r\n",
    );
}

#[test]
fn what_is_not_understood_is_refused() {
    for text in [
        "create function f() returns int as $$ select  1 $$ language sql;",
        "do $$ begin   null; end $$;",
        "alter table t add column x int, drop column y;",
        "grant select, insert on t to bob",
        "set transaction isolation level read committed",
        "vacuum analyze t",
        "explain (analyze, buffers) select 1",
        "load data infile 'x' into table t",
        "create sequence s start 1",
        "\\d users",
        "select (1",
        "select   'open",
        "select 1 /* open",
    ] {
        let refused = format_sql(text, Dialect::Postgres);
        assert_eq!(refused, Err(FormatError::NotUnderstood), "{text}");
    }
}

#[test]
fn what_is_not_understood_stays_beside_what_is() {
    postgres(
        "show  search_path; select  1;",
        "show  search_path;\n\nSELECT 1;",
    );
    postgres(
        "select  1;\ncopy t from stdin;\n1\tselect   a\n\\.\nselect  1;",
        "SELECT 1;\n\ncopy t from stdin;\n1\tselect   a\n\\.\nselect  1;",
    );
}

#[test]
fn a_comment_does_not_push_the_comma_away() {
    postgres(
        "select a.name /* n */, b from t",
        "SELECT a.name /* n */, b\nFROM t",
    );
}

#[test]
fn merge_takes_a_line_a_branch() {
    postgres(
        "merge into t using s on t.id = s.id and s.live when matched and s.gone then delete \
         when matched then update set a = s.a, b = s.b when not matched then insert (a) \
         values (s.a) when not matched by source then do nothing returning t.id;",
        "MERGE INTO t\nUSING s\nON t.id = s.id\n    AND s.live\nWHEN MATCHED AND s.gone THEN\n    \
         DELETE\nWHEN MATCHED THEN\n    UPDATE SET a = s.a, b = s.b\nWHEN NOT MATCHED THEN\n    \
         INSERT (a)\n    VALUES (s.a)\nWHEN NOT MATCHED BY SOURCE THEN\n    DO NOTHING\n\
         RETURNING t.id;",
    );
    for odd in [
        "merge into t using s",
        "merge into t using s on a when matched then signal",
    ] {
        let refused = format_sql(odd, Dialect::Postgres);
        assert_eq!(refused, Err(FormatError::NotUnderstood), "{odd}");
    }
}

#[test]
fn no_statement_is_upper_cased_in_part() {
    postgres(
        "explain analyze verbose select 1",
        "EXPLAIN ANALYZE VERBOSE\nSELECT 1",
    );
    postgres(
        "create unique index concurrently if not exists i on t (a)",
        "CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS i ON t (a)",
    );
    postgres(
        "create table t (id int generated always as identity, local text)",
        "CREATE TABLE t (\n    id int GENERATED ALWAYS AS IDENTITY,\n    local text\n)",
    );
    mysql(
        "create table t (id int unsigned auto_increment) engine=InnoDB default charset=utf8mb4",
        "CREATE TABLE t (\n    id int UNSIGNED AUTO_INCREMENT\n) ENGINE = InnoDB DEFAULT \
         CHARSET = utf8mb4",
    );
    postgres(
        "select percentile_cont(0.5) within group (order by a), sum(b) over (order by c groups \
         between unbounded preceding and current row exclude ties) from t group by grouping \
         sets ((a), (b)) fetch first 5 rows only",
        "SELECT\n    percentile_cont(0.5) WITHIN GROUP (ORDER BY a),\n    sum(b) OVER (ORDER BY c GROUPS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW \
         EXCLUDE TIES)\nFROM t\nGROUP BY GROUPING SETS ((a), (b))\nFETCH FIRST 5 ROWS ONLY",
    );
    postgres("begin transaction;commit", "BEGIN TRANSACTION;\n\nCOMMIT");
}

/// The script after formatting what lies between the two `|`.
fn selection(marked: &str) -> Option<String> {
    let start = marked.find('|').unwrap_or_default();
    let end = marked.rfind('|').unwrap_or_default() - 1;
    let mut script = marked.replace('|', "");
    let found = format_selection(&script, start..end, Dialect::Postgres);
    let replacement = found.ok().flatten()?;
    script.replace_range(replacement.range, &replacement.text);
    Some(script)
}

#[test]
fn a_selection_keeps_its_indentation_and_its_surroundings() {
    let table = [
        (
            "x;\n    |select a from t\n    where b|\ny",
            "x;\n    SELECT a\n    FROM t\n    WHERE b\ny",
        ),
        // Blanks at its ends stay, and so does what follows them.
        (
            "select 1|\n\nfrom t\n  |limit 1",
            "select 1\n\nFROM t\n  limit 1",
        ),
        // A token is taken whole, and a dotted name with its parts.
        ("sel|ect t.ord|er from t", "SELECT t.order from t"),
        ("  |select 'a\n  b'|", "  SELECT 'a\n  b'"),
        (
            "a;\r\n|select b from c|\r\n",
            "a;\r\nSELECT b\r\nFROM c\r\n",
        ),
        (
            "|select a -- x|\r\nfrom t\r\n",
            "SELECT a -- x\r\nfrom t\r\n",
        ),
    ];
    for (marked, expected) in table {
        assert_eq!(selection(marked).as_deref(), Some(expected), "{marked:?}");
    }
    assert_eq!(selection("a|  \n |b"), None);
}

#[test]
fn offsets_stay_with_their_tokens() {
    let before = "select a,b\nfrom   t -- x";
    let after = format_sql(before, Dialect::Postgres).unwrap_or_default();
    let map = OffsetMap::new(before, &after, Dialect::Postgres);
    for word in ["select", "a", "b", "from", "t", "-- x"] {
        let at = before.find(word).unwrap_or_default();
        let carried = map.carry(at + 1);
        let found = &after[carried - 1..];
        assert!(found.to_lowercase().starts_with(word), "{word}: {found}");
    }
    assert_eq!(map.carry(before.len()), after.len());
    // In a run of blanks the cursor stays with its line.
    assert_eq!(
        map.carry(before.find("  t").unwrap_or_default() + 1),
        after.len() - 6
    );
}

#[test]
fn lesser_shapes_are_whole_too() {
    postgres(
        "insert into t default values on conflict do nothing",
        "INSERT INTO t DEFAULT VALUES\nON CONFLICT\nDO NOTHING",
    );
    mysql(
        "create table t (a int, key k (a))",
        "CREATE TABLE t (\n    a int,\n    KEY k (a)\n)",
    );
    let text = "with x as (select 1) merge into t using x on a when matched then delete";
    let refused = format_sql(text, Dialect::Postgres);
    assert_eq!(refused, Err(FormatError::NotUnderstood));
}

#[test]
fn the_indentation_changes_only_the_blanks_that_open_lines() {
    let source = "select a, case when b then 1 else 2 end from t where x = 1 and y in (select z from u where w or v)";
    let four = format_sql(source, Dialect::Postgres).unwrap_or_default();
    assert!(four.contains("\n    AND"), "{four}");
    let units = [1, 2, 3, 4, 8].map(Indentation::Spaces);
    for indentation in units.into_iter().chain([Indentation::Tabs]) {
        let formatted = format_sql_with(source, Dialect::Postgres, indentation).unwrap_or_default();
        let unit = match indentation {
            Indentation::Spaces(width) => " ".repeat(usize::from(width)),
            Indentation::Tabs => "\t".to_string(),
        };
        let expected: Vec<String> = four
            .lines()
            .map(|line| {
                let code = line.trim_start_matches(' ');
                unit.repeat((line.len() - code.len()) / 4) + code
            })
            .collect();
        assert_eq!(formatted, expected.join("\n"), "{indentation:?}");
        let again = format_sql_with(&formatted, Dialect::Postgres, indentation);
        assert_eq!(again.as_deref(), Ok(formatted.as_str()));
    }
}

#[test]
fn markers_stay_whole_and_touching_colons_stay_colons() {
    use crate::parameters_in;
    for dialect in [Dialect::Postgres, Dialect::MySql] {
        for source in [
            "select json_object('a':x), :y from t",
            "select array[:a, :b] from t",
            "select a[1:n], a[:(:n)] from t",
        ] {
            let formatted = format_sql(source, dialect).unwrap();
            assert_eq!(
                parameters_in(&formatted, dialect).len(),
                parameters_in(source, dialect).len(),
                "{dialect:?}: {formatted}"
            );
        }
    }
}

#[test]
fn a_block_comment_ending_a_list_formats_the_same_twice() {
    postgres("select a, b\n/* c */ from t", "SELECT a, b /* c */\nFROM t");
    postgres(
        "update t set a = 1, b = 2 /* c */ where c",
        "UPDATE t\nSET a = 1, b = 2 /* c */\nWHERE c",
    );
    postgres(
        "insert into t (a, b) values (1, 2), (3, 4) /* c */ returning a",
        "INSERT INTO t (a, b)\nVALUES (1, 2), (3, 4) /* c */\nRETURNING a",
    );
    // Inside the list it still ends its line.
    postgres(
        "select a, /* c */\n b from t",
        "SELECT\n    a, /* c */\n    b\nFROM t",
    );
}

#[test]
fn an_alias_named_filter_or_over_keeps_its_case() {
    mysql(
        "select max(a) Filter from t",
        "SELECT max(a) Filter\nFROM t",
    );
    mysql(
        "select (1) Over, (2) Filter from t",
        "SELECT (1) Over, (2) Filter\nFROM t",
    );
    mysql("select sum(a) Over from t", "SELECT sum(a) Over\nFROM t");
    postgres(
        "select count(*) filter (where a), sum(a) over w, sum(b) over (order by c) from t",
        "SELECT count(*) FILTER (WHERE a), sum(a) OVER w, sum(b) OVER (ORDER BY c)\nFROM t",
    );
}
