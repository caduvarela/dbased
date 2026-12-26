//! `|` marks the cursor. One row per line of the table in docs/PROJECT.md 15.2 and per rule
//! under it.

use crate::*;
use Dialect::{MySql, Postgres, Sqlite};
use Place::{Column, NewName, Table, TargetColumn, Unknown};

const ALL: [Dialect; 3] = [Postgres, MySql, Sqlite];

fn at(marked: &str, dialect: Dialect) -> CompletionContext {
    let cursor = marked.find('|').expect("a cursor mark");
    let statement = marked.replacen('|', "", 1);
    completion_context(&statement, cursor, dialect)
}

fn names(names: &[Name]) -> String {
    names
        .iter()
        .map(|name| name.text.as_str())
        .collect::<Vec<_>>()
        .join(".")
}

fn relation(relation: &Relation) -> String {
    let source = match &relation.source {
        Source::Table { schema, name } => match schema {
            Some(schema) => format!("{}.{}", schema.text, name.text),
            None => name.text.clone(),
        },
        Source::Query(outputs) => format!("({})", columns(outputs)),
    };
    match &relation.alias {
        Some(alias) => format!("{source} {}", alias.text),
        None => source,
    }
}

fn columns(outputs: &[Output]) -> String {
    let described: Vec<String> = outputs
        .iter()
        .map(|output| match output {
            Output::Column(name) => name.text.clone(),
            Output::AllOf(None) => "*".to_owned(),
            Output::AllOf(Some(table)) => format!("{}.*", table.text),
            Output::Relations(relations) => format!("of[{}]", list(relations)),
        })
        .collect();
    described.join(", ")
}

fn list(relations: &[Relation]) -> String {
    relations
        .iter()
        .map(relation)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The scopes, innermost first, separated by `/`.
fn scopes(context: &CompletionContext) -> String {
    let scopes: Vec<String> = context
        .scopes
        .iter()
        .map(|scope| list(&scope.relations))
        .collect();
    scopes.join(" / ")
}

fn check(dialects: &[Dialect], rows: &[(&str, Place, &str)]) {
    for dialect in dialects {
        for (marked, place, expected) in rows {
            let context = at(marked, *dialect);
            assert_eq!(context.place, *place, "{dialect:?} {marked}");
            assert_eq!(scopes(&context), *expected, "{dialect:?} {marked}");
        }
    }
}

#[test]
fn table_positions() {
    check(
        &ALL,
        &[
            ("select * from |", Table, ""),
            ("select * from us|", Table, ""),
            ("select * from users join |", Table, "users"),
            (
                "select * from users left outer join or| on 1 = 1",
                Table,
                "users",
            ),
            ("select * from users, |", Table, "users"),
            ("insert into |", Table, ""),
            ("update |", Table, ""),
            ("delete from |", Table, ""),
            ("alter table |", Table, ""),
            ("drop table if exists |", Table, ""),
            ("drop table users, |", Table, "users"),
            ("drop view |", Table, ""),
            ("truncate table |", Table, ""),
            ("truncate |", Table, ""),
            ("delete from users using |", Table, "users"),
            ("explain analyze select * from |", Table, ""),
            ("create view v as select * from |", Table, ""),
        ],
    );
}

#[test]
fn column_positions() {
    check(
        &ALL,
        &[
            ("select | from users", Column, "users"),
            ("select id, na| from users u", Column, "users u"),
            ("select distinct | from users", Column, "users"),
            ("select * from users where |", Column, "users"),
            ("select * from users where id = |", Column, "users"),
            ("select * from users where id = 1 and |", Column, "users"),
            ("select * from users where id in (1, |)", Column, "users"),
            (
                "select * from users u join orders o on |",
                Column,
                "users u, orders o",
            ),
            ("select * from users group by id having |", Column, "users"),
            ("select * from users group by |", Column, "users"),
            ("select * from users order by id desc, |", Column, "users"),
            ("delete from users where |", Column, "users"),
            (
                "delete from users where id = 1 returning |",
                Column,
                "users",
            ),
            ("select count(|) from users", Column, "users"),
            ("select coalesce(nickname, |) from users", Column, "users"),
            ("select extract(year from |) from users", Column, "users"),
            ("select case when | from users", Column, "users"),
            ("select a * | from users", Column, "users"),
            ("update users set email = |", Column, "users"),
            ("update users u set email = |, id = 1", Column, "users u"),
            ("update users set email = 'a' where |", Column, "users"),
            ("select * from t where a is distinct from |", Column, "t"),
        ],
    );
}

#[test]
fn target_columns() {
    check(
        &ALL,
        &[
            ("insert into users (|", TargetColumn, "users"),
            ("insert into users (id, |)", TargetColumn, "users"),
            (
                "insert into users (id, em|) values (1, 2)",
                TargetColumn,
                "users",
            ),
            ("update users set |", TargetColumn, "users"),
            ("update users set id = 1, |", TargetColumn, "users"),
            ("select * from a join b using (|", TargetColumn, "a, b"),
        ],
    );
    check(
        &[Postgres, Sqlite],
        &[
            (
                "insert into t (a) values (1) on conflict (|",
                TargetColumn,
                "t",
            ),
            (
                "insert into t (a) values (1) on conflict (a) do update set |",
                TargetColumn,
                "t",
            ),
            (
                "insert into t (a) values (1) on conflict (a) do update set a = |",
                Column,
                "t",
            ),
            ("insert into t (a) values (1) returning |", Column, "t"),
        ],
    );
    check(
        &[MySql],
        &[
            ("insert into t set |", TargetColumn, "t"),
            (
                "insert into t (a) values (1) on duplicate key update |",
                TargetColumn,
                "t",
            ),
        ],
    );
}

#[test]
fn listed_columns_are_reported() {
    let listed = |marked| names(&at(marked, Postgres).listed).replace('.', ",");

    assert_eq!(listed("insert into users (id, |)"), "id");
    assert_eq!(listed("insert into users (|, id, email)"), "id,email");
    assert_eq!(listed("update users set id = 1, |"), "id");
    assert_eq!(
        listed("update users set |, email = 'a' where x = 1"),
        "email"
    );
    assert_eq!(
        listed("insert into t (a, b) values (1, 2) on conflict (|"),
        ""
    );
    assert_eq!(listed("select * from users where |"), "");
}

#[test]
fn the_values_of_an_insert_do_not_see_the_target() {
    check(
        &ALL,
        &[
            ("insert into t (a) values (|)", Column, ""),
            ("insert into t (a) select | from u", Column, "u"),
            ("insert into t select * from u where |", Column, "u"),
        ],
    );
}

#[test]
fn after_a_table_or_an_expression_only_a_new_name_fits() {
    check(
        &ALL,
        &[
            ("select * from users |", NewName, "users"),
            ("select * from users wh|", NewName, "users"),
            ("select * from users u |", NewName, "users u"),
            ("select * from users as |", NewName, "users"),
            ("select a as | from t", NewName, "t"),
            ("select a x| from t", NewName, "t"),
            ("select * | from t", NewName, "t"),
            ("select * from t where a = 1 an|", NewName, "t"),
            ("select * from t where a is null |", NewName, "t"),
            ("select * from t order by a |", NewName, "t"),
            ("select * from t limit |", NewName, "t"),
            ("select count(*) |", NewName, ""),
            ("select cast(a as |) from t", NewName, "t"),
            ("with |", NewName, ""),
            ("with x| as (select 1) select 1", NewName, ""),
            ("create table |", NewName, ""),
            ("create table if not exists us|", NewName, ""),
            ("insert into t |", NewName, "t"),
            ("update t |", NewName, "t"),
        ],
    );
    check(&[Postgres], &[("select a::| from t", NewName, "t")]);
}

#[test]
fn an_unknown_statement_keeps_its_relations() {
    check(
        &ALL,
        &[
            ("|", Unknown, ""),
            ("se|", Unknown, ""),
            ("grant select on t |", Unknown, "t"),
            ("create index i on users (|", Unknown, "users"),
            ("alter table users add column |", Unknown, "users"),
            ("vacuum | users", Unknown, ""),
            ("lock x.|", Unknown, ""),
        ],
    );
}

#[test]
fn a_dot_at_the_cursor_ends_the_name() {
    for dialect in ALL {
        let context = at("select u.| from users u", dialect);

        assert_eq!(context.place, Column, "{dialect:?}");
        assert_eq!(names(&context.qualifier), "u");
        assert_eq!(context.typed, "");
        assert_eq!(context.word, Span { start: 9, end: 9 });
        assert_eq!(scopes(&context), "users u");
    }
    let joined = at("select * from users u where u.|from", Postgres);
    assert_eq!(joined.place, Column);
}

#[test]
fn qualifiers_go_with_the_word() {
    let context = at("select public.users.em| from public.users", Postgres);
    assert_eq!(context.place, Column);
    assert_eq!(names(&context.qualifier), "public.users");
    assert_eq!(context.typed, "em");
    assert_eq!(context.word, Span { start: 20, end: 22 });

    let schema = at("select * from sales.|", Postgres);
    assert_eq!(schema.place, Table);
    assert_eq!(names(&schema.qualifier), "sales");

    let quoted = at("select \"My T\".| from x \"My T\"", Postgres);
    assert_eq!(quoted.qualifier[0].text, "My T");
    assert!(quoted.qualifier[0].quoted);

    assert_eq!(at("select (a).| from t", Postgres).place, Unknown);
}

#[test]
fn the_word_covers_the_whole_name_and_only_its_start_is_typed() {
    let context = at("select * from us|ers", Postgres);

    assert_eq!(context.typed, "us");
    assert_eq!(context.word, Span { start: 14, end: 19 });
    assert!(!context.quoted);
    assert_eq!(scopes(&context), "");
}

#[test]
fn an_unterminated_quoted_name_ends_at_the_cursor() {
    for (marked, dialect) in [
        ("select \"Na| from t", Postgres),
        ("select \"Na| from t", Sqlite),
        ("select `Na| from t", MySql),
        ("select `Na| from t", Sqlite),
        ("select [Na| from t", Sqlite),
        ("select \"Na|\n from t", Postgres),
    ] {
        let context = at(marked, dialect);

        assert_eq!(context.place, Column, "{dialect:?} {marked}");
        assert!(context.quoted);
        assert_eq!(context.typed, "Na");
        assert_eq!(context.word, Span { start: 7, end: 10 });
        assert_eq!(scopes(&context), "t", "{dialect:?} {marked}");
    }
}

#[test]
fn a_closed_quote_belongs_to_the_word() {
    let context = at("select * from \"Or|\"", Postgres);
    assert_eq!(context.place, Table);
    assert!(context.quoted);
    assert_eq!(context.typed, "Or");
    assert_eq!(context.word, Span { start: 14, end: 18 });

    assert_eq!(at("select * from \"Orders\"|", Postgres).place, NewName);
}

#[test]
fn set_operators_start_a_branch_that_shares_only_the_ctes() {
    for operator in ["union", "union all", "intersect", "except"] {
        let marked = format!("with x as (select 1) select a from t {operator} select | from u");
        let context = at(&marked, Postgres);

        assert_eq!(context.place, Column, "{marked}");
        assert_eq!(scopes(&context), "u");
        assert_eq!(context.ctes.len(), 1);
    }
    check(
        &ALL,
        &[("select | from t union select b from u", Column, "t")],
    );
}

#[test]
fn a_second_select_starts_anew() {
    check(
        &ALL,
        &[
            ("select |\nselect * from t", Column, ""),
            ("select * from t\nselect | from u", Column, "u"),
        ],
    );
    let context = at("with x as (select 1) select * from x\nselect |", Postgres);
    assert!(context.ctes.is_empty());
}

#[test]
fn a_subquery_sees_the_scopes_around_it() {
    check(
        &ALL,
        &[
            (
                "select * from users u where exists (select 1 from orders o where |)",
                Column,
                "orders o / users u",
            ),
            (
                "select (select max(|) from orders) from users",
                Column,
                "orders / users",
            ),
            // The derived table has nothing to name yet.
            (
                "select * from (select | from orders) o",
                Column,
                "orders / () o",
            ),
            (
                "select * from a where x in (select y from b where z in (select | from c))",
                Column,
                "c / b / a",
            ),
        ],
    );
}

#[test]
fn subqueries_and_ctes_give_the_names_of_their_select_list() {
    let outputs = |marked: &str| scopes(&at(marked, Postgres));

    assert_eq!(
        outputs("select | from (select a, t.b, a + 1 as c, count(*) total, 1, a + 1 from t) s"),
        "(a, b, c, total) s"
    );
    assert_eq!(
        outputs("select | from (select * from users) s"),
        "(*, of[users]) s"
    );
    assert_eq!(
        outputs("select | from (select u.*, o.id from users u, orders o) s"),
        "(u.*, id, of[users u, orders o]) s"
    );
    assert_eq!(
        outputs("select | from (select a from t union select b from u) s"),
        "(a) s"
    );
}

#[test]
fn ctes_are_visible_in_later_ones_and_in_the_statement() {
    let context = at(
        "with x as (select id, total from orders) select x.|",
        Postgres,
    );
    assert_eq!(context.place, Column);
    assert_eq!(context.ctes.len(), 1);
    assert_eq!(context.ctes[0].name.text, "x");
    assert_eq!(columns(&context.ctes[0].outputs), "id, total");

    check(
        &ALL,
        &[
            (
                "with x (a, b) as (select 1, 2) select | from x",
                Column,
                "(a, b) x",
            ),
            (
                "with x as (select id from orders), y as (select | from x) select 1",
                Column,
                "(id) x",
            ),
            (
                "with x as (select id from orders) select | from x as z",
                Column,
                "(id) z",
            ),
        ],
    );
    let recursive = at(
        "with recursive r (n) as (select 1 union all select | from r) select 1",
        Postgres,
    );
    assert_eq!(scopes(&recursive), "(n) r");
    let later = at("with a as (select |), b as (select 1) select 1", Postgres);
    assert!(later.ctes.is_empty());
}

#[test]
fn excluded_stands_for_the_target() {
    let marked = "insert into t (a) values (1) on conflict (a) do update set a = excluded.|";
    let context = at(marked, Postgres);

    assert_eq!(context.place, Column);
    assert_eq!(names(&context.qualifier), "excluded");
    assert_eq!(scopes(&context), "t, t excluded");
}

#[test]
fn nothing_is_offered_inside_text_numbers_and_parameters() {
    use Silence::{Comment, Number, Parameter};
    let string = Place::Never(Silence::String);
    let rows = [
        ("select 'us|", ALL.as_slice(), string),
        ("select 'us|' from t", &ALL, string),
        ("select 'it''|s' from t", &ALL, string),
        ("select \"us|\" from t", &[MySql], string),
        ("select $$ us|", &[Postgres], string),
        ("select 1 -- us|", &ALL, Place::Never(Comment)),
        ("select 1 # us|", &[MySql], Place::Never(Comment)),
        ("select /* us| */ 1", &ALL, Place::Never(Comment)),
        ("select /* us|", &ALL, Place::Never(Comment)),
        ("select 1|", &ALL, Place::Never(Number)),
        ("select 1.|", &ALL, Place::Never(Number)),
        (
            "select * from t where a = :us|",
            &ALL,
            Place::Never(Parameter),
        ),
        ("select @us|", &[MySql, Sqlite], Place::Never(Parameter)),
        ("select $1|", &[Postgres], Place::Never(Parameter)),
    ];
    for (marked, dialects, place) in rows {
        for dialect in dialects {
            assert_eq!(at(marked, *dialect).place, place, "{dialect:?} {marked}");
        }
    }
    assert_eq!(at("select 'us'| from t", Postgres).place, NewName);
}

#[test]
fn the_table_being_typed_is_not_a_relation() {
    check(
        &ALL,
        &[
            ("select * from us|", Table, ""),
            ("select * from orders join us| on 1 = 1", Table, "orders"),
        ],
    );
}

const QUERIES: [&str; 10] = [
    "select u.id, o.total from users u join orders o on o.user_id = u.id where u.email like 'a%'",
    "with x as (select id, total from orders) select x.id, sum(x.total) from x group by 1",
    "insert into users (id, email) values (1, 'é') on conflict (id) do update set email = excluded.email",
    "update orders set total = total * 2 where user_id in (select id from users) returning *",
    "delete from users using orders where orders.user_id = users.id and users.id::text = $1",
    "select \"Ünï\".\"Cöl\" from \"Ünï\" where 名前 = '名' -- ü\norder by 名前",
    "select * from (select `a`, [b] from t) s union all select /* c */ 1, :x",
    "with recursive r (n) as (select 1 union all select n + 1 from r) select * from r",
    "create table if not exists t (a int primary key, b text default 'x')",
    "select ((a) from t where exists (select 1 from (b join c using (id)))) )) ( x.",
];

#[test]
fn every_prefix_and_cursor_holds_up() {
    for query in QUERIES {
        for dialect in ALL {
            for end in (0..=query.len()).filter(|&end| query.is_char_boundary(end)) {
                let prefix = &query[..end];
                for cursor in [end, end / 2, 0, end.saturating_sub(1)] {
                    let context = completion_context(prefix, cursor, dialect);
                    let word = context.word;
                    assert!(
                        word.start <= word.end && word.end <= prefix.len(),
                        "{prefix}"
                    );
                    assert!(prefix.is_char_boundary(word.start), "{prefix}");
                    assert!(prefix.is_char_boundary(word.end), "{prefix}");
                }
            }
            for cursor in 0..=query.len() + 1 {
                completion_context(query, cursor, dialect);
            }
        }
    }
}

#[test]
fn deep_and_repeated_nesting_stays_bounded() {
    let deep = format!("select {}|", "(".repeat(20_000));
    at(&deep, Postgres);
    let closed = format!("select {}| from t", "(select ".repeat(5_000));
    at(&closed, Postgres);
    let mut ctes = String::from("with c0 as (select * from t a, t b)");
    for index in 1..40 {
        let previous = index - 1;
        ctes.push_str(&format!(
            ", c{index} as (select * from c{previous} a, c{previous} b)"
        ));
    }
    at(&format!("{ctes} select | from c39"), Postgres);
}

#[test]
#[ignore = "timing; run in release on a quiet machine"]
fn finder_cost() {
    let typical = typical_statement();
    let worst = worst_statement();
    for (label, statement) in [("typical", typical), ("worst", worst)] {
        let cursor = statement.find(" where ").expect("a where clause") + " where ".len();
        let mut samples: Vec<_> = (0..1_000)
            .map(|_| {
                let started = std::time::Instant::now();
                std::hint::black_box(completion_context(&statement, cursor, Postgres));
                started.elapsed()
            })
            .collect();
        samples.sort();
        let started = std::time::Instant::now();
        std::hint::black_box(tokenize(&statement, Postgres));
        println!("{label}: tokenizing alone {:?}", started.elapsed());
        println!(
            "{label}: {} bytes, p50 {:?}, p99 {:?}",
            statement.len(),
            samples[499],
            samples[989]
        );
    }
}

/// About 2.8 KB: a few CTEs, joins and a long select list.
fn typical_statement() -> String {
    let cte = |index: usize| {
        format!(
            "c{index} as (select id, user_id, total, created_at from orders_{index} \
             where total > 10 and status in ('paid', 'sent'))"
        )
    };
    let ctes: Vec<String> = (0..8).map(cte).collect();
    let columns: Vec<String> = (0..150).map(|index| format!("u.column_{index}")).collect();
    format!(
        "with {} select {} from users u join c0 on c0.user_id = u.id \
         left join c1 on c1.user_id = u.id where u.active and u.id > 1 group by 1 order by 2",
        ctes.join(", "),
        columns.join(", ")
    )
}

/// 256 KB, the largest script split on every edit, as one statement.
fn worst_statement() -> String {
    let mut statement = String::from("select * from users u where u.id in (0");
    let mut index = 1;
    while statement.len() < 256 * 1024 {
        statement.push_str(&format!(
            ", (select max(id) from t{index} x where x.a = u.a)"
        ));
        index += 1;
    }
    statement.push_str(") and u.name = 'a'");
    statement
}
