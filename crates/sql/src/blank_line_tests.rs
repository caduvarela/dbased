use crate::tests::{assert_statement_from_agrees, split};
use crate::*;
use Dialect::{MySql, Postgres, Sqlite};

const ALL: &[Dialect] = &[Postgres, MySql, Sqlite];
const PG: &[Dialect] = &[Postgres];
const MY: &[Dialect] = &[MySql];
const LITE: &[Dialect] = &[Sqlite];
const PG_LITE: &[Dialect] = &[Postgres, Sqlite];

/// Each row lists the statements a script must split into; they are joined by a blank line.
const SEPARATED: &[(&[Dialect], &[&str])] = &[
    (ALL, &["begin", "select * from information_schema.tables"]),
    (ALL, &["select 1", "select 2", "select 3"]),
    (ALL, &["select * from t", "delete from t where a = 1"]),
    (ALL, &["delete from t", "update t set a = 1", "commit"]),
    (ALL, &["update t set a = 1 where b = 2", "rollback"]),
    (ALL, &["insert into t values (1)", "select 1"]),
    (ALL, &["insert into t (a) select b from u", "select 1"]),
    (
        ALL,
        &[
            "with a as (select 1) select * from a",
            "with b as (select 2) select * from b",
        ],
    ),
    (ALL, &["explain select * from t", "delete from t"]),
    (ALL, &["select * from t for update", "select 2"]),
    (
        ALL,
        &[
            "select count(*) from t",
            "drop table if exists t",
            "truncate table u",
        ],
    ),
    (ALL, &["create table t (a int)", "insert into t values (1)"]),
    (
        ALL,
        &[
            "create unique index i on t (a)",
            "select a from t order by a desc",
            "select 2",
        ],
    ),
    (
        ALL,
        &[
            "savepoint a",
            "rollback to savepoint a",
            "release savepoint a",
            "select 'on'",
        ],
    ),
    (
        ALL,
        &["-- first\nselect 1 -- trailing", "-- second\nselect 2"],
    ),
    (
        ALL,
        &[
            "select 1",
            "/* about the next */\n\n-- and more\n\nselect 2",
        ],
    ),
    (ALL, &["select case when a then 1 end from t", "select 2"]),
    (PG, &["set search_path to app", "show search_path"]),
    (PG, &["delete from t returning *", "select 1"]),
    (PG, &["do $$ begin end $$;select 1", "select 2"]),
    (PG, &["create table t (a int)", "select * from t"]),
    (MY, &["use app", "show tables", "replace into t values (1)"]),
    (MY, &["set @a = 1", "select @a"]),
    (LITE, &["pragma foreign_keys", "vacuum"]),
    (PG_LITE, &["create table t as select 1", "select * from t"]),
    (
        &[Postgres, MySql],
        &[
            "select * from information_schema.tables",
            "select * from information_schema.columns",
            "create schema teste",
            "create table teste.tabela (\n  id serial primary key,\n  nome text \n)",
            "drop table teste.tabela",
        ],
    ),
    (
        PG,
        &[
            "create schema if not exists s authorization u",
            "create view s.v as select 1",
        ],
    ),
    (
        ALL,
        &[
            "alter table t add column a int",
            "select * from t",
            "alter table t drop column a",
            "drop table t",
            "alter table u rename to v",
            "alter /* c */ table v add b int",
            "truncate table v",
        ],
    ),
    (
        PG,
        &[
            "alter table t owner to u",
            "comment on table t is 'x'",
            "select 1",
        ],
    ),
    (
        ALL,
        &[
            "create view v as select 1",
            "select * from v",
            "drop view v",
        ],
    ),
    (
        ALL,
        &[
            "create view v as with a as (select 1) select * from a",
            "select * from v",
        ],
    ),
    (
        PG,
        &[
            "create materialized view v as select 1",
            "refresh materialized view v",
        ],
    ),
    (
        &[Postgres, MySql],
        &[
            "grant select on t to u",
            "revoke select on t from u",
            "select 1",
        ],
    ),
    (
        PG,
        &[
            "create or replace function f() returns trigger language plpgsql as $$ begin\n\nreturn new end $$",
            "create trigger x before insert or update on t for each row execute function f()",
            "insert into t values (1)",
        ],
    ),
    (PG, &["do $$ begin end $$", "select 1"]),
];

/// Texts that hold a blank line and must stay one statement.
const WHOLE: &[(&[Dialect], &str)] = &[
    // Explaining prefixes: a split would run the statement.
    (ALL, "explain\n\ndelete from t"),
    (ALL, "explain analyze\n\ndelete from t"),
    (ALL, "explain\n\nanalyze\n\nupdate t set a = 1"),
    (PG, "explain (analyze, buffers)\n\ndelete from t"),
    (PG, "explain analyze verbose\n\ndelete from t"),
    (MY, "explain format=json\n\ndelete from t"),
    (MY, "explain format = tree\n\nselect 1"),
    (MY, "describe\n\ndelete from t"),
    (MY, "desc\n\nupdate t set a = 1"),
    (MY, "analyze\n\ndelete from t"),
    (LITE, "explain query plan\n\ndelete from t"),
    // WITH lists without their main verb.
    (ALL, "with a as (select 1)\n\nselect * from a"),
    (ALL, "with a as (select 1)\n\ndelete from t"),
    (ALL, "with a as (select 1),\n\nb as (select 2) select 3"),
    (
        PG,
        "with d as (delete from t returning *)\n\ninsert into u select * from d",
    ),
    (ALL, "explain with a as (select 1)\n\ndelete from t"),
    // Inserts without their rows.
    (ALL, "insert into t\n\nselect * from u"),
    (ALL, "insert into t (a, b)\n\nselect a, b from u"),
    (
        ALL,
        "insert into t (a)\n\nwith x as (select 1) select * from x",
    ),
    (ALL, "insert into t with x as (select 1)\n\nselect * from x"),
    (ALL, "insert into t values\n\n(1)"),
    (ALL, "insert into t values (1),\n\n(2)"),
    (ALL, "insert into t\n\nvalues (1)"),
    (MY, "insert into t\n\nset a = 1"),
    (MY, "replace into t\n\nselect * from u"),
    // CREATE ... AS and definitions with bodies.
    (ALL, "create table t as\n\nselect * from u"),
    (
        ALL,
        "create table t as\n\nwith x as (select 1) select * from x",
    ),
    (ALL, "create view v as\n\nselect 1"),
    (ALL, "create view v as select 1\n\nunion select 2"),
    (PG, "create materialized view v as select 1\n\nwith no data"),
    (
        PG,
        "create or replace function f() returns int\n\nlanguage sql\n\nas $$ select 1 $$",
    ),
    (
        PG,
        "create function f() returns int language sql\n\nbegin atomic\n\nselect 1;\n\nend",
    ),
    (PG, "create rule r as on delete to t do\n\ndelete from u"),
    (
        PG,
        "create rule r as on delete to t do instead\n\ndelete from u",
    ),
    (
        PG,
        "create trigger x before\n\nupdate on t execute function f()",
    ),
    (PG, "create policy p on t for\n\nselect using (true)"),
    (
        PG,
        "create schema s create table t (a int)\n\ncreate table u (a int)",
    ),
    (PG, "create schema\n\ncreate table t (a int)"),
    (PG, "create schema authorization\n\nselect"),
    (PG, "create table t (a int) on commit\n\ndrop"),
    (MY, "create procedure p()\n\ndelete from t"),
    (
        MY,
        "create procedure p()\n\nbegin\n\nselect 1;\n\ndelete from t;\n\nend",
    ),
    (
        MY,
        "create definer=`a`@`b` trigger x before insert on t for each row\n\nset new.a = 1",
    ),
    (
        MY,
        "create event e on schedule every 1 day do\n\ndelete from t",
    ),
    (
        MY,
        "create event e on schedule every 1 day\n\ndo delete from t",
    ),
    (MY, "create table t (a int)\n\nselect * from u"),
    (MY, "create table t (a int)\n\nreplace select * from u"),
    (
        LITE,
        "create trigger x after insert on t begin\n\ndelete from u;\n\nend",
    ),
    (
        LITE,
        "create trigger x after insert on t\n\nbegin delete from u; end",
    ),
    // Set operators.
    (ALL, "select 1 union\n\nselect 2"),
    (ALL, "select 1 union all\n\nselect 2"),
    (ALL, "select 1\n\nunion\n\nselect 2"),
    (PG_LITE, "select 1 intersect\n\nselect 2"),
    (PG_LITE, "select 1 except all\n\nselect 2"),
    // UPDATE and its SET; upserts and MERGE.
    (ALL, "update t\n\nset a = 1"),
    (ALL, "update t set\n\na = 1"),
    (MY, "update t\n\nset a = 1\n\nwhere id = 2"),
    (
        PG_LITE,
        "insert into t values (1) on conflict do\n\nupdate set a = 1",
    ),
    (
        PG_LITE,
        "insert into t values (1) on conflict (a)\n\ndo update set a = 1",
    ),
    (
        PG_LITE,
        "insert into t values (1) on conflict do update\n\nset a = 1",
    ),
    (
        MY,
        "insert into t values (1) on duplicate key\n\nupdate a = 1",
    ),
    (
        PG,
        "merge into t using u on t.a = u.a when matched then\n\nupdate set a = 1",
    ),
    (
        PG,
        "merge into t using u on t.a = u.a when matched then\n\ndelete",
    ),
    (
        PG,
        "merge into t using u on t.a = u.a\n\nwhen not matched then\n\ninsert values (1)",
    ),
    // Grants, locking clauses, cursors and prepared statements.
    (ALL, "grant select,\n\nupdate on t to u"),
    (ALL, "grant\n\ndelete on t to u"),
    (ALL, "revoke\n\nselect, insert on t from u"),
    (ALL, "select * from t for\n\nupdate"),
    (PG, "select * from t for no key\n\nupdate"),
    (PG, "prepare x as\n\ndelete from t"),
    (MY, "prepare x from\n\n'select 1'"),
    (PG, "declare c cursor for\n\nselect 1"),
    (PG, "copy (\n\nselect 1\n\n) to stdout"),
    (PG, "copy t from stdin\n\nwith (format csv)"),
    // ALTER actions.
    (ALL, "alter table t\n\ndrop column a"),
    (ALL, "alter table t add column a int,\n\ndrop column b"),
    (ALL, "alter table t\n\nalter column a set default 1"),
    (
        PG,
        "alter table t add foreign key (a) references u on delete\n\nset null",
    ),
    (
        PG,
        "alter default privileges in schema s\n\ngrant select on tables to u",
    ),
    (PG, "alter extension e\n\ndrop table t"),
    (MY, "alter table t\n\ncomment 'x'"),
    (ALL, "grant select on t to u\n\nwith grant option"),
    (
        ALL,
        "create view v as with a as (select 1)\n\nselect * from a",
    ),
    (ALL, "create view v as select 1\n\nwith check option"),
    (PG, "comment on table t is\n\n'x'"),
    (
        PG,
        "create function f() returns int language sql as $$ select 1 $$\n\nset search_path = s",
    ),
    (
        PG,
        "create function f() returns int language sql\n\nselect 1",
    ),
    (MY, "alter table t\n\ntruncate partition p"),
    (MY, "alter event e do\n\ndelete from t"),
    // Unfinished endings and continuations.
    (ALL, "select a,\n\nb from t"),
    (ALL, "select a +\n\nb from t"),
    (ALL, "select *\n\nfrom t"),
    (ALL, "select * from t\n\nwhere a = 1"),
    (ALL, "delete from t\n\nwhere a = 1"),
    (ALL, "delete from t where a = 1\n\nand b = 2"),
    (ALL, "delete from t where a = 1 or\n\nexists (select 1)"),
    (ALL, "delete from\n\nt"),
    (ALL, "select (\n\nselect 1\n\n)"),
    (ALL, "select * from t where a in (\n\nselect 1)"),
    (ALL, "select * from t\n\norder by a\n\nlimit 1"),
    (ALL, "select * from t\n\njoin u on t.a = u.a"),
    (MY, "select a, count(*) from t group by a\n\nwith rollup"),
    (ALL, "select case when a then\n\nb end from t"),
    (ALL, "select case when a then 1\n\nend from t"),
    (ALL, "release\n\nsavepoint a"),
    (ALL, "rollback to\n\nsavepoint a"),
    (MY, "show\n\ncreate table t"),
    (MY, "create database d character\n\nset utf8mb4"),
    (PG, "create sequence s\n\nstart with 5"),
    // Unknown or unreadable heads.
    (ALL, "(select 1)\n\nselect 2"),
    (ALL, "something odd\n\nselect 1"),
    (ALL, "select 1\n\nsomething odd"),
    (MY, "select 1 /*! for update */\n\nselect 2"),
    (MY, "select 1\n\n/*!40101 union */\n\nselect 2"),
    (MY, "begin not atomic\n\nselect 1"),
    // Blank lines inside tokens.
    (ALL, "select 'a\n\nselect 2'"),
    (ALL, "select \"a\n\nselect 2\""),
    (ALL, "select 1 /* a\n\nselect 2 */"),
    (PG, "do $$\nbegin\n\nselect 1;\n\nend\n$$"),
    (PG, "select $tag$\n\nselect 2\n\n$tag$"),
    (MY, "select `a\n\nselect 2`"),
    (LITE, "select [a\n\nselect 2]"),
    // Nothing but comments on one side.
    (ALL, "-- header\n\nselect 1"),
    (ALL, "select 1\n\n-- footer"),
];

fn all_scripts() -> Vec<(Dialect, String)> {
    let mut scripts = Vec::new();
    for (dialects, statements) in SEPARATED {
        for dialect in *dialects {
            scripts.push((*dialect, statements.join("\n\n")));
        }
    }
    for (dialects, text) in WHOLE {
        for dialect in *dialects {
            scripts.push((*dialect, (*text).to_string()));
        }
    }
    // Every text also in every other dialect and after or before a neighbour, for invariants.
    for (_, text) in WHOLE {
        for dialect in ALL {
            scripts.push((
                *dialect,
                format!("begin\n\n{text}\n\ncommit;\n\n{text};\n\n"),
            ));
            scripts.push((*dialect, text.replace('\n', "\r\n")));
        }
    }
    for extra in [
        "DELIMITER $$\nselect 1\n\nselect 2$$\nDELIMITER ;\n\nselect 3\n\nselect 4",
        "select 1;\n\n\n\nselect 2\n\n;\n\n-- c\n\nselect 3 -- d\n\n-- e\n",
        "select 1 -- a\r\n\r\nselect 2",
        "\n\nselect 'x\n\nselect 1",
        "select (\n\nselect 1\n\nselect 2",
    ] {
        for dialect in ALL {
            scripts.push((*dialect, extra.to_string()));
        }
    }
    scripts
}

fn collapse_blank_lines(source: &str) -> String {
    let mut collapsed = source.replace("\r\n", "\n");
    while collapsed.contains("\n\n") {
        collapsed = collapsed.replace("\n\n", "\n");
    }
    collapsed
}

#[test]
fn blank_lines_separate_clear_statements() {
    for (dialects, expected) in SEPARATED {
        for &dialect in *dialects {
            for separator in ["\n\n", "\r\n\r\n", "\n  \t\n\n"] {
                let script = expected.join(separator);
                // A `;` inside a row's text splits as always.
                let expected: Vec<&str> =
                    expected.iter().flat_map(|text| text.split(';')).collect();
                assert_eq!(split(&script, dialect), expected, "{dialect:?} {script:?}");
            }
        }
    }
}

#[test]
fn doubtful_blank_lines_do_not_separate() {
    for (dialects, text) in WHOLE {
        for &dialect in *dialects {
            let statements = split(text, dialect);
            let without_blank_lines = split(&collapse_blank_lines(text), dialect).len();
            assert_eq!(
                statements.len(),
                without_blank_lines,
                "{dialect:?} {text:?}"
            );
        }
    }
}

// Invariant (a).
#[test]
fn scripts_without_blank_lines_split_on_terminators_only() {
    for (dialect, script) in all_scripts() {
        let collapsed = collapse_blank_lines(&script);
        let statements = split_statements(&collapsed, dialect);
        for pair in statements.windows(2) {
            assert!(pair[0].terminator.is_some(), "{dialect:?} {collapsed:?}");
        }
    }
}

#[test]
fn statement_from_agrees_with_splitting_on_every_script() {
    for (dialect, script) in all_scripts() {
        assert_statement_from_agrees(&script, dialect);
    }
}

// Invariant (b).
#[test]
fn every_statement_splits_to_itself() {
    for (dialect, script) in all_scripts() {
        // A custom delimiter lets `;` stay inside a statement.
        if script.starts_with("DELIMITER") {
            continue;
        }
        for statement in split_statements(&script, dialect) {
            let text = statement.text(&script);
            assert_eq!(split(text, dialect), vec![text], "{dialect:?} {script:?}");
        }
    }
}

// Invariant (c).
#[test]
fn spans_are_ordered_trimmed_and_cover_every_significant_token() {
    for (dialect, script) in all_scripts() {
        let statements = split_statements(&script, dialect);
        let mut previous_end = 0;
        for statement in &statements {
            assert!(
                statement.span.start >= previous_end,
                "{dialect:?} {script:?}"
            );
            let text = statement.text(&script);
            assert_eq!(text.trim_start(), text, "{dialect:?} {script:?}");
            assert_eq!(text.trim_end_matches([' ', '\n', '\t']), text, "{script:?}");
            previous_end = statement
                .terminator
                .map_or(statement.span.end, |span| span.end);
        }
        if script.starts_with("DELIMITER") {
            continue;
        }
        for token in tokenize(&script, dialect) {
            if token.kind.is_trivia() || token.text(&script) == ";" {
                continue;
            }
            let covered = statements.iter().any(|statement| {
                statement.span.start <= token.span.start && token.span.end <= statement.span.end
            });
            assert!(covered, "{dialect:?} {script:?} {token:?}");
        }
    }
}

// Invariant (d).
#[test]
fn removing_blank_lines_from_a_statement_changes_nothing() {
    for (dialect, script) in all_scripts() {
        if script.starts_with("DELIMITER") {
            continue;
        }
        for statement in split_statements(&script, dialect) {
            let collapsed = collapse_blank_lines(statement.text(&script));
            // @NOTE: a blank line inside a string is content, but never a boundary either way.
            assert_eq!(
                split(&collapsed, dialect).len(),
                1,
                "{dialect:?} {collapsed:?}"
            );
        }
    }
}

#[test]
fn comments_below_the_blank_line_belong_to_the_next_statement() {
    let script = "select 1 -- one\n-- still one\n\n-- two\n\nselect 2";
    assert_eq!(
        split(script, Postgres),
        vec!["select 1 -- one\n-- still one", "-- two\n\nselect 2"]
    );
}

#[test]
fn a_blank_line_leaves_no_terminator_and_the_gap_belongs_above() {
    let script = "select 1\n\nselect 2;\n\nselect 3";
    let statements = split_statements(script, Postgres);
    assert_eq!(statements[0].terminator, None);
    assert!(statements[1].terminator.is_some());
    for (cursor, expected) in [(8, "select 1"), (9, "select 1"), (10, "select 2")] {
        let found = statement_at(&statements, cursor).map(|statement| statement.text(script));
        assert_eq!(found, Some(expected), "{cursor}");
    }
}

#[test]
fn custom_delimiter_sections_ignore_blank_lines() {
    let script = "DELIMITER $$\nselect 1\n\nselect 2$$\nDELIMITER ;\nselect 3\n\nselect 4";
    assert_eq!(
        split(script, MySql),
        vec!["select 1\n\nselect 2", "select 3", "select 4"]
    );
}

#[test]
fn pasted_tool_scripts_keep_routine_bodies_whole() {
    let script = "-- FUNCTION: public.f()\n\n-- DROP FUNCTION public.f();\n\n\
        CREATE OR REPLACE FUNCTION public.f()\n\n    RETURNS trigger\n\n    LANGUAGE 'plpgsql'\n\
        AS $BODY$\nbegin\n\n  delete from t;\n\n  return new;\n\nend\n$BODY$;\n\n\
        ALTER FUNCTION public.f()\n\n    OWNER TO postgres;";
    let statements = split(script, Postgres);
    assert_eq!(statements.len(), 2);
    assert!(statements[0].starts_with("-- FUNCTION"));
    assert!(statements[0].ends_with("$BODY$"));
}

#[test]
fn half_typed_prefixes_hold_up() {
    for (dialect, script) in all_scripts() {
        for end in (0..=script.len()).filter(|&index| script.is_char_boundary(index)) {
            split_statements(&script[..end], dialect);
        }
    }
}

#[test]
fn read_only_and_schema_effect_stay_conservative() {
    let two_reads = "select 1\n\nselect 2";
    assert!(!is_clearly_read_only(two_reads, Postgres));
    assert_eq!(schema_effect(two_reads, Postgres), SchemaEffect::MayChange);
    assert!(!is_clearly_read_only("explain\n\ndelete from t", Postgres));
}
