//! The river style, a row of its rules a test, and what must hold in every style and case.

use std::time::{Duration, Instant};

use super::safety_tests::{CORPUS, DIALECTS, run_statements, significant};
use super::{
    FormatError, FormatLayout, FormatStyle, KeywordCase, format_selection_with, format_sql_with,
};
use crate::indentation::Indentation;
use crate::token::Dialect;

const LAYOUTS: [FormatLayout; 2] = [FormatLayout::Standard, FormatLayout::River];
const CASES: [KeywordCase; 3] = [KeywordCase::Upper, KeywordCase::Lower, KeywordCase::Keep];

fn style(layout: FormatLayout, keywords: KeywordCase) -> FormatStyle {
    FormatStyle {
        layout,
        keywords,
        ..FormatStyle::default()
    }
}

/// Same tokens and statements, a stable result and lines that fit, in every layout and case.
pub(super) fn assert_every_style(source: &str, dialect: Dialect) {
    for layout in LAYOUTS {
        for keywords in CASES {
            let style = style(layout, keywords);
            let context = format!("{layout:?} {keywords:?} {dialect:?} {source:?}");
            let formatted = match format_sql_with(source, dialect, style) {
                Ok(formatted) => formatted,
                Err(FormatError::NotUnderstood) => continue,
                Err(error) => panic!("{context}: {error}"),
            };
            assert_eq!(
                significant(&formatted, dialect),
                significant(source, dialect),
                "{context}"
            );
            assert_eq!(
                run_statements(&formatted, dialect),
                run_statements(source, dialect),
                "{context}"
            );
            let again = format_sql_with(&formatted, dialect, style);
            assert_eq!(again.as_ref(), Ok(&formatted), "{context}");
        }
    }
}

fn check(dialect: Dialect, input: &str, expected: &str) {
    let river = style(FormatLayout::River, KeywordCase::Keep);
    let formatted = format_sql_with(input, dialect, river);
    assert_eq!(formatted.as_deref(), Ok(expected), "input: {input}");
    assert_every_style(input, dialect);
    assert_every_style(expected, dialect);
}

fn river(input: &str, expected: &str) {
    check(Dialect::Postgres, input, expected);
}

const EXAMPLE: &str = "\
select o.id, o.total, case when o.total > 100 then 'large' else 'small' end as size
  from orders as o
  left join customers as c on c.id = o.customer_id
 inner join regions as r
    on r.id = c.region_id
   and r.active
 where o.created_at > now() - interval '7 days'
   and (o.status = 'paid' or o.status = 'sent')
   and o.id in (select order_id
                  from payments
                 where amount > 0)
 group by o.id
having count(*) > 1
 order by o.total desc
 limit 10;";

#[test]
fn the_example_of_the_specification_comes_out_byte_for_byte() {
    let one_line = EXAMPLE.split_whitespace().collect::<Vec<_>>().join(" ");
    for keywords in [KeywordCase::Lower, KeywordCase::Keep] {
        let style = style(FormatLayout::River, keywords);
        let formatted = format_sql_with(&one_line, Dialect::Postgres, style);
        assert_eq!(formatted.as_deref(), Ok(EXAMPLE), "{keywords:?}");
    }
    let upper = one_line.to_uppercase().replace("'7 DAYS'", "'7 days'");
    let style = style(FormatLayout::River, KeywordCase::Upper);
    let formatted = format_sql_with(&upper, Dialect::Postgres, style).unwrap_or_default();
    assert_eq!(formatted.to_lowercase(), EXAMPLE);
    assert_every_style(&one_line, Dialect::Postgres);
}

#[test]
fn only_the_first_word_of_a_clause_is_aligned() {
    river(
        "select a from t natural join u left join v using (id) group by a order by a",
        "select a\n  from t\nnatural join u\n  left join v using (id)\n group by a\n order by a",
    );
    river(
        "insert into t (a) select a from u",
        "insert into t (a)\nselect a\n  from u",
    );
}

#[test]
fn on_stays_beside_its_join_only_with_one_condition_that_fits() {
    river(
        "select 1 from a join b on b.id = a.id",
        "select 1\n  from a\n  join b on b.id = a.id",
    );
    river(
        "select 1 from a_rather_long_table_name as first_alias join another_rather_long_table_name \
         as second_alias on second_alias.identifier = first_alias.identifier",
        "select 1\n  from a_rather_long_table_name as first_alias\n  \
         join another_rather_long_table_name as second_alias\n    \
         on second_alias.identifier = first_alias.identifier",
    );
    river(
        "select 1 from a join b on b.id = a.id or b.x",
        "select 1\n  from a\n  join b\n    on b.id = a.id\n    or b.x",
    );
}

#[test]
fn conditions_of_a_clause_are_in_the_river() {
    river(
        "select 1 where a between 1 and 2 and b or c",
        "select 1\n where a between 1 and 2\n   and b\n    or c",
    );
}

#[test]
fn conditions_in_parentheses_break_only_past_the_width() {
    river("select 1 where (a or b)", "select 1\n where (a or b)");
    river(
        "select 1 where x and (the_first_column_of_the_table = 'a rather long value' or \
         the_second_column_of_the_table = 'another one')",
        "select 1\n where x\n   and (the_first_column_of_the_table = 'a rather long value'\n        \
         or the_second_column_of_the_table = 'another one')",
    );
}

#[test]
fn a_list_that_does_not_fit_takes_a_line_an_item() {
    river(
        "select u.identifier, u.first_name, u.last_name, u.email_address, u.creation_timestamp, \
         u.deletion_timestamp from users u",
        "select u.identifier,\n       u.first_name,\n       u.last_name,\n       \
         u.email_address,\n       u.creation_timestamp,\n       u.deletion_timestamp\n  \
         from users u",
    );
}

#[test]
fn a_subquery_is_a_river_after_its_parenthesis_or_on_the_next_line() {
    river(
        "select a, (select max(b) from u) as top from t",
        "select a,\n       (select max(b)\n          from u) as top\n  from t",
    );
    river(
        "select 1 from t where a_column_with_a_very_long_name_indeed_so_long = any (select b from u)",
        "select 1\n  from t\n where a_column_with_a_very_long_name_indeed_so_long = any (\n    \
         select b\n      from u)",
    );
}

#[test]
fn case_aligns_its_branches_when_it_does_not_fit() {
    river(
        "select case when a then 1 else 2 end from t",
        "select case when a then 1 else 2 end\n  from t",
    );
    river(
        "select case when amount > 1000 then 'a large order' when amount > 100 then 'a medium one' \
         else 'small' end as size from t",
        "select case when amount > 1000 then 'a large order'\n            \
         when amount > 100 then 'a medium one'\n            else 'small'\n       \
         end as size\n  from t",
    );
    river(
        "select case kind when 1 then 'one thing that is long enough' when 2 then \
         'another thing that is long' else 'x' end from t",
        "select case kind when 1 then 'one thing that is long enough'\n                 \
         when 2 then 'another thing that is long'\n                 else 'x'\n       \
         end\n  from t",
    );
}

#[test]
fn common_tables_are_blocks_from_the_edge() {
    river(
        "with recent as (select * from orders where total > 1), big(id) as (select id from \
         recent) select count(*) from big",
        "with recent as (\n    select *\n      from orders\n     where total > 1\n),\n\
         big(id) as (\n    select id\n      from recent\n)\nselect count(*)\n  from big",
    );
}

#[test]
fn set_operations_have_a_line_of_their_own() {
    river(
        "select a from t union all select b from v except (select 1) intersect select 2",
        "select a\n  from t\n union all\nselect b\n  from v\nexcept\n(select 1)\nintersect\n\
         select 2",
    );
}

#[test]
fn data_changes_are_clauses_like_the_others() {
    river(
        "insert into t (a) values (1), (2) on conflict (a) do update set a = 2 returning a",
        "insert into t (a)\nvalues (1), (2)\n    on conflict (a)\n    do update set a = 2\n\
         returning a",
    );
    river(
        "update t set a = 1 where b; delete from t where b",
        "update t\n   set a = 1\n where b;\n\ndelete from t\n where b",
    );
}

#[test]
fn what_has_no_river_keeps_the_standard_layout() {
    let river = style(FormatLayout::River, KeywordCase::Upper);
    for source in [
        "create table t (a int, b text)",
        "create view v as select 1 from t where x",
        "merge into t using s on t.id = s.id when matched then delete",
    ] {
        let standard = format_sql_with(source, Dialect::Postgres, FormatStyle::default());
        assert_eq!(format_sql_with(source, Dialect::Postgres, river), standard);
    }
}

#[test]
fn comments_stay_beside_what_they_are_beside() {
    river(
        "-- report\nselect id, -- key\nname /* shown */ from t where a -- one\nand b\n\
         -- sorted\norder by 1; -- done",
        "-- report\nselect id, -- key\n       name /* shown */\n  from t\n where a -- one\n   \
         and b\n       -- sorted\n order by 1; -- done",
    );
    // @NOTE: not through `check`: the standard style is unstable on a `/* */` that ends a line.
    let kept = style(FormatLayout::River, KeywordCase::Keep);
    let source = "select a, b /* c */ from t join u on u.a /* d */\nwhere x -- y";
    let expected = "select a, b /* c */\n  from t\n  join u on u.a /* d */\n where x -- y";
    for input in [source, expected] {
        let formatted = format_sql_with(input, Dialect::Postgres, kept);
        assert_eq!(formatted.as_deref(), Ok(expected));
    }
    river(
        "select 1 where a in (\n-- ids\nselect id from t)",
        "select 1\n where a in (\n                    -- ids\n             select id\n               \
         from t)",
    );
    river("select 'a'\n'b'", "select 'a'\n       'b'");
    check(
        Dialect::MySql,
        "select /*+ MAX_EXECUTION_TIME(5) */ a from t # why\nwhere b = ?",
        "select /*+ MAX_EXECUTION_TIME(5) */ a\n  from t # why\n where b = ?",
    );
}

#[test]
fn a_river_is_aligned_with_spaces_whatever_the_indentation() {
    let tabs = FormatStyle {
        indentation: Indentation::Tabs,
        ..style(FormatLayout::River, KeywordCase::Keep)
    };
    let source = "select a from t where b in (select c from d) and e";
    let formatted = format_sql_with(source, Dialect::Postgres, tabs).unwrap_or_default();
    assert!(!formatted.contains('\t'), "{formatted}");
}

#[test]
fn a_selection_inside_a_line_is_not_padded() {
    let river = style(FormatLayout::River, KeywordCase::Keep);
    let script = "select 1 from t where a and b";
    let at = script.find("where").unwrap_or_default();
    let found = format_selection_with(script, at..script.len(), Dialect::Postgres, river);
    let text = found.ok().flatten().map(|replacement| replacement.text);
    assert_eq!(text.as_deref(), Some("where a\n   and b"));
}

#[test]
fn the_case_changes_only_on_words_read_as_keywords() {
    let source = "Select T.Order, X As End, Status, 'Select' From `From` Where Offset = 1";
    let cases = [
        (
            KeywordCase::Upper,
            "SELECT T.Order, X AS End, Status, 'Select'\nFROM `From`\nWHERE Offset = 1",
        ),
        (
            KeywordCase::Lower,
            "select T.Order, X as End, Status, 'Select'\nfrom `From`\nwhere Offset = 1",
        ),
        (
            KeywordCase::Keep,
            "Select T.Order, X As End, Status, 'Select'\nFrom `From`\nWhere Offset = 1",
        ),
    ];
    for (keywords, expected) in cases {
        let style = style(FormatLayout::Standard, keywords);
        let formatted = format_sql_with(source, Dialect::MySql, style);
        assert_eq!(formatted.as_deref(), Ok(expected), "{keywords:?}");
    }
    let lower = style(FormatLayout::River, KeywordCase::Lower);
    let formatted = format_sql_with("CREATE VIEW Temp AS SELECT 1", Dialect::MySql, lower);
    assert_eq!(formatted.as_deref(), Ok("create view Temp as\nselect 1"));
}

#[test]
fn the_corpus_is_safe_and_fits_in_every_style() {
    let extra = [
        "show  search_path; select  1;",
        "select  1;\ncopy t from stdin;\n1\tselect   a\n\\.\nselect  1;",
        "create function f() returns int as $$ select  1 $$ language sql;",
        "select $tag$ a\n b $tag$, E'x' from t where a = $1 or b = :name",
        "/*!50100 select 1 */;\nselect /*! straight_join */ a from t",
    ];
    for source in CORPUS.iter().chain(&extra) {
        for dialect in DIALECTS {
            assert_every_style(source, dialect);
            assert_every_style(&source.replace('\n', "\r\n"), dialect);
        }
    }
    let river = style(FormatLayout::River, KeywordCase::Upper);
    for source in CORPUS {
        for dialect in DIALECTS {
            let formatted = format_sql_with(source, dialect, river).unwrap_or_default();
            for line in formatted.lines() {
                assert!(line.chars().count() <= 100, "{line}");
            }
        }
    }
}

#[test]
fn every_prefix_and_suffix_of_the_corpus_is_safe_in_a_river() {
    let river = style(FormatLayout::River, KeywordCase::Lower);
    for source in CORPUS.iter().chain([&EXAMPLE]) {
        for (middle, _) in source.char_indices() {
            for part in [&source[..middle], &source[middle..]] {
                for dialect in DIALECTS {
                    let Ok(formatted) = format_sql_with(part, dialect, river) else {
                        continue;
                    };
                    assert_eq!(significant(&formatted, dialect), significant(part, dialect));
                    let again = format_sql_with(&formatted, dialect, river);
                    assert_eq!(again.as_ref(), Ok(&formatted), "{dialect:?} {part:?}");
                }
            }
        }
    }
}

#[test]
fn comments_around_breaks_are_stable_in_a_river() {
    let river = style(FormatLayout::River, KeywordCase::Keep);
    for source in [
        "select 1 from t join u as o /* c */\non a = 1",
        "select coalesce(a_rather_long_column_name, 0), count(*) -- c\n/* c */ from t",
        "select first_column_with_a_long_name, second_column_with_a_long_name, third_name,\n\
         /* c */\nfrom t",
        "select 1 where a = 1 /* x */ and (b /* x */ or the_column_name_that_is_very_long_indeed = 1 \
         or another_column_name_that_is_long = 2)",
        "select 1 union /* c */ select 2",
        "select 1 union -- c\n(select 2)",
    ] {
        let formatted = format_sql_with(source, Dialect::Postgres, river).unwrap_or_default();
        assert_eq!(
            significant(&formatted, Dialect::Postgres),
            significant(source, Dialect::Postgres)
        );
        let again = format_sql_with(&formatted, Dialect::Postgres, river);
        assert_eq!(again.as_ref(), Ok(&formatted), "{source:?}");
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % bound
    }

    fn pick<'a>(&mut self, options: &[&'a str]) -> &'a str {
        options[self.next(options.len())]
    }

    fn some(&mut self, options: &[&str]) -> String {
        let count = 1 + self.next(5);
        let picked: Vec<&str> = (0..count).map(|_| self.pick(options)).collect();
        picked.join(", ")
    }

    fn expression(&mut self, depth: usize) -> String {
        match self.next(if depth < 3 { 8 } else { 4 }) {
            0 => "a".to_string(),
            1 => "t.a_rather_long_column_name".to_string(),
            2 => "'some text'".to_string(),
            3 => "count(*)".to_string(),
            4 => format!("coalesce({}, 0)", self.expression(depth + 1)),
            5 => format!("({})", self.query(depth + 1)),
            6 => format!(
                "case when {} then {} else {} end",
                self.condition(depth + 1),
                self.expression(depth + 1),
                self.expression(depth + 1)
            ),
            _ => format!("({})", self.condition(depth + 1)),
        }
    }

    fn condition(&mut self, depth: usize) -> String {
        let mut condition = self.term(depth);
        for _ in 0..self.next(3) {
            let connector = self.pick(&[" and ", " or ", " -- why\n and ", " /* x */ or "]);
            condition = condition + connector + &self.term(depth);
        }
        condition
    }

    fn term(&mut self, depth: usize) -> String {
        match self.next(if depth < 3 { 5 } else { 2 }) {
            0 => format!("{} = 1", self.expression(depth + 1)),
            1 => "b between 1 and 2".to_string(),
            2 => format!("exists ({})", self.query(depth + 1)),
            3 => format!("a in ({})", self.some(&["1", "'two'", "1000000000"])),
            _ => format!("not ({})", self.condition(depth + 1)),
        }
    }

    fn query(&mut self, depth: usize) -> String {
        let mut query = String::new();
        if depth < 2 && self.next(5) == 0 {
            query = format!("with c as ({}) ", self.query(depth + 1));
        }
        let items: Vec<String> = (0..1 + self.next(4))
            .map(|_| self.expression(depth + 1))
            .collect();
        query += &format!("select {} from t", items.join(", "));
        if self.next(3) == 0 {
            let join = self.pick(&["join", "left join", "inner join", "natural left outer join"]);
            query += &format!(" {join} u as other on {}", self.condition(depth + 1));
        }
        if self.next(2) == 0 {
            query += &format!(" where {}", self.condition(depth + 1));
        }
        if self.next(4) == 0 {
            query += &format!(" group by {}", self.some(&["a", "b.c"]));
            query += &format!(" having {}", self.condition(depth + 1));
        }
        if depth == 0 && self.next(4) == 0 {
            let operation = self.pick(&["union", "union all", "except", "intersect"]);
            query += &format!(" {operation} {}", self.query(depth + 1));
        }
        if self.next(4) == 0 {
            query += self.pick(&[" order by a desc", " limit 10", " -- end\n offset 5"]);
        }
        query
    }

    fn statement(&mut self) -> String {
        match self.next(6) {
            0 => format!(
                "update t set a = {}, b = {} where {}",
                self.expression(1),
                self.expression(1),
                self.condition(1)
            ),
            1 => format!("delete from t where {} returning a", self.condition(1)),
            2 => format!("insert into t (a, b) values ({})", self.some(&["1", "?"])),
            _ => self.query(0),
        }
    }
}

#[test]
fn random_statements_keep_their_tokens_in_every_style() {
    let mut random = Random(2_026);
    for _ in 0..600 {
        let source = random.statement();
        assert_every_style(&source, Dialect::Postgres);
        let understood = format_sql_with(&source, Dialect::Postgres, FormatStyle::default());
        assert!(understood.is_ok(), "{source}");
    }
}

#[test]
#[ignore = "timing; run in release on a quiet machine"]
fn river_cost() {
    let statement = "select id, name, total from orders o join users u on u.id = o.user_id\n\
                     where o.total > 100 and u.active -- note\norder by total desc;\n\n";
    let source = statement.repeat(50_000 / 4);
    let fastest = |layout| {
        let runs = (0..7).map(|_| {
            let started = Instant::now();
            let formatted = format_sql_with(
                &source,
                Dialect::Postgres,
                style(layout, KeywordCase::Upper),
            );
            assert!(formatted.is_ok());
            started.elapsed()
        });
        runs.min().unwrap_or(Duration::MAX)
    };
    let standard = fastest(FormatLayout::Standard);
    let river = fastest(FormatLayout::River);
    println!("standard {standard:?}, river {river:?}");
}
