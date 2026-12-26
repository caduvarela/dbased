//! The default style, one readable pair a construct.

use super::format_sql;
use crate::token::Dialect;

fn check(dialect: Dialect, input: &str, expected: &str) {
    let formatted = format_sql(input, dialect);
    assert_eq!(formatted.as_deref(), Ok(expected), "input: {input}");
    let again = format_sql(expected, dialect);
    assert_eq!(again.as_deref(), Ok(expected), "not stable: {input}");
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
fn what_is_not_understood_stays_as_it_is() {
    for text in [
        "create function f() returns int as $$ select  1 $$ language sql;",
        "do $$ begin   null; end $$;",
        "copy t from stdin;\n1\tselect   a\n\\.\nselect  1;",
        "\\d users",
        "select (1",
        "select   'open",
        "select 1 /* open",
    ] {
        postgres(text, text);
    }
    mysql(
        "DELIMITER //\ncreate procedure p() begin select 1; end //\nDELIMITER ;\nselect 2;",
        "DELIMITER //\ncreate procedure p() begin select 1; end //\nDELIMITER ;\nSELECT 2;",
    );
    mysql(
        "create trigger g before insert on t for each row begin set new.a = 1;  end;",
        "create trigger g before insert on t for each row begin set new.a = 1;  end;",
    );
}
