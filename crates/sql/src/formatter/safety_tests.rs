//! What must hold for any input: same tokens, same statements, a stable result and no panic.

use std::time::{Duration, Instant};

use super::{FormatError, OffsetMap, format_sql, format_sql_with};
use crate::indentation::{Indentation, MAX_INDENT};
use crate::run_scope::{RunScope, statements_in};
use crate::scanner::tokenize;
use crate::token::{Dialect, TokenKind};

pub(super) const DIALECTS: [Dialect; 3] = [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite];

pub(super) const CORPUS: [&str; 24] = [
    "select distinct on (a) a, b from (select * from x) as y join (select 1) z using (id) \
     where not exists (select 1) for update skip locked",
    "explain analyze select sum(x) filter (where y) over (order by z rows between unbounded \
     preceding and current row) from t",
    "with x as materialized (select 1), y(a) as (select 2) delete from t using x where t.id in \
     (select a from y)",
    "select * from a natural left outer join b cross join c, d group by 1 having count(*) > 1",
    "alter table t add column x int not null default 0, drop column y",
    "grant select, insert on t to bob",
    "select a::text, -x, +y, ~z, - 1, a - -1, a-b, (-1), 2*-3, a=-1, a<->b from t",
    "select * from t where (a = 1 or b = 2) and c like 'x%' escape '!'",
    "begin;\nset @x := 1;\nselect @@global.max_connections, _utf8'a', x'0F', 1e-3, a[1:2], a.* \
     from `t`;\ncommit;",
    "(select 1) union (select 2) order by 1",
    "select * from t;;\n\n;",
    "/*!40101 SET NAMES utf8 */;\n/*!40101 SET x=1 */;\nselect 1--2\n",
    "select 1\n\nselect 2\n\n-- c\n\nupdate t set a=1",
    "select a\n-- own\nfrom t\n/* block\n\n over lines */\nwhere x",
    "select \"Quoted   Name\", 'two  spaces\n\n and lines', $tag$ a ; b $tag$, U&'x', E'\\'' from t",
    "select data ? 'k', data ?| array['a'], data #>> '{a,b}', %(name)s, {{ template }} from t",
    "select '1'\n-- between\n'2'",
    "create table t (a int, b text) partition by range (a)",
    "create index i on t (a, lower(b)) where a > 0",
    "select u.id, u.first_name, u.last_name, u.email_address, u.created_at, \
     coalesce(o.total_amount, 0) as total from users as u inner join (select user_id, \
     sum(total) as total_amount from orders group by user_id) o on o.user_id = u.id where u.id \
     in (1000001,1000002,1000003,1000004,1000005,1000006,1000007,1000008,1000009,1000010)",
    "select coalesce(first_value(amount) over (partition by customer_id, region order by \
     created_at desc), 0) from payments_archive",
    "SELECT * FROM t WHERE a = 1 -- one\n AND b = 2 # two\n;",
    "\u{feff}select 1",
    "insert into t values (1, 'a'), (2, 'b') -- tail",
];

/// Everything but whitespace, words in one case.
pub(super) fn significant(source: &str, dialect: Dialect) -> Vec<(TokenKind, String)> {
    tokenize(source, dialect)
        .iter()
        .filter(|token| token.kind != TokenKind::Whitespace)
        .map(|token| {
            let text = token.text(source).trim_end_matches('\r');
            let text = match token.kind {
                TokenKind::Word => text.to_ascii_lowercase(),
                _ => text.to_string(),
            };
            (token.kind, text)
        })
        .collect()
}

pub(super) fn run_statements(source: &str, dialect: Dialect) -> Vec<Vec<(TokenKind, String)>> {
    let spans = statements_in(source, RunScope::All, dialect).unwrap_or_default();
    spans
        .iter()
        .map(|span| {
            let mut tokens = significant(span.text(source), dialect);
            tokens.retain(|(kind, _)| !kind.is_trivia());
            tokens
        })
        .collect()
}

fn assert_safe(source: &str, dialect: Dialect) {
    let formatted = match format_sql(source, dialect) {
        Ok(formatted) => formatted,
        Err(FormatError::NotUnderstood) => return,
        Err(error) => panic!("{dialect:?} {source:?}: {error}"),
    };
    assert_eq!(
        significant(&formatted, dialect),
        significant(source, dialect),
        "{dialect:?} {source:?}"
    );
    assert_eq!(
        run_statements(&formatted, dialect),
        run_statements(source, dialect),
        "{dialect:?} {source:?}"
    );
    let again = format_sql(&formatted, dialect);
    assert_eq!(again.as_ref(), Ok(&formatted), "{dialect:?} {source:?}");
}

#[test]
fn corpus_keeps_its_tokens_and_statements() {
    for source in CORPUS {
        for dialect in DIALECTS {
            assert_safe(source, dialect);
            assert_safe(&source.replace('\n', "\r\n"), dialect);
        }
    }
}

#[test]
fn every_indentation_keeps_the_corpus_safe_and_stable() {
    let units = (1..=MAX_INDENT).map(Indentation::Spaces);
    for indentation in units.chain([Indentation::Tabs]) {
        for source in CORPUS {
            for dialect in DIALECTS {
                let formatted = match format_sql_with(source, dialect, indentation) {
                    Ok(formatted) => formatted,
                    Err(FormatError::NotUnderstood) => continue,
                    Err(error) => panic!("{dialect:?} {source:?}: {error}"),
                };
                assert_eq!(
                    significant(&formatted, dialect),
                    significant(source, dialect)
                );
                let again = format_sql_with(&formatted, dialect, indentation);
                assert_eq!(again.as_ref(), Ok(&formatted), "{indentation:?} {source:?}");
            }
        }
    }
}

#[test]
fn lines_of_the_corpus_fit_the_width() {
    for source in CORPUS {
        let formatted = format_sql(source, Dialect::Postgres).unwrap_or_default();
        for line in formatted.lines() {
            assert!(line.chars().count() <= 100, "{line}");
        }
    }
}

#[test]
fn every_prefix_and_suffix_of_the_corpus_is_safe() {
    for source in CORPUS {
        for (middle, _) in source.char_indices() {
            for dialect in DIALECTS {
                assert_safe(&source[..middle], dialect);
                assert_safe(&source[middle..], dialect);
            }
        }
    }
}

/// Garbage may be refused, but never panics and never gives an unstable result.
#[test]
fn random_fragments_are_stable() {
    let pieces = [
        "select",
        "from",
        "where",
        "and",
        "or",
        "between",
        "case",
        "when",
        "end",
        "a",
        "(",
        ")",
        "[",
        "]",
        ",",
        ";",
        ".",
        "=",
        "-",
        "<",
        ">",
        "::",
        "@",
        "?",
        ":",
        "*",
        "/",
        "#",
        "'s'",
        "`m`",
        "$1",
        "1",
        "-- c\n",
        "/* d */",
        "\n",
        "\n\n",
        "join",
        "on",
        "as",
        "with",
        "set",
        "values",
        "create",
        "table",
        "delimiter",
        "$$",
        "'",
        "/*",
        "a_very_long_name_to_break",
    ];
    let mut seed: u64 = 12_345;
    let mut next = |bound: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % bound
    };
    for _ in 0..4_000 {
        let mut source = String::new();
        for _ in 0..next(16) {
            source.push_str(pieces[next(pieces.len())]);
            if next(3) != 0 {
                source.push(' ');
            }
        }
        for dialect in DIALECTS {
            if let Ok(formatted) = format_sql(&source, dialect) {
                let again = format_sql(&formatted, dialect);
                assert_eq!(again.as_ref(), Ok(&formatted), "{dialect:?} {source:?}");
            }
        }
    }
}

#[test]
fn deep_nesting_does_not_overflow() {
    let source = format!("select {}1{}", "(".repeat(20_000), ")".repeat(20_000));
    assert_safe(&source, Dialect::Postgres);
}

#[test]
fn a_five_thousand_line_script_formats_quickly() {
    let statement = "select id, name, total from orders o join users u on u.id = o.user_id\n\
                     where o.total > 100 and u.active -- note\norder by total desc;\n\n\
                     update t set a = case when b then 1 else 2 end where id = 3;\n";
    let source = statement.repeat(1_000);
    assert!(source.lines().count() >= 5_000);
    let started = Instant::now();
    let formatted = format_sql(&source, Dialect::Postgres);
    let elapsed = started.elapsed();
    println!("formatted {} lines in {elapsed:?}", source.lines().count());
    assert!(formatted.is_ok());
    // @NOTE: generous, to catch quadratic work in an unoptimized build on a busy machine.
    assert!(elapsed < Duration::from_secs(3));
}

#[test]
#[ignore = "timing; run in release on a quiet machine"]
fn formatter_cost() {
    let statement = "select id, name, total from orders o join users u on u.id = o.user_id\n\
                     where o.total > 100 and u.active -- note\norder by total desc;\n\n";
    for lines in [1_000, 5_000, 50_000] {
        let source = statement.repeat(lines / 4);
        let started = Instant::now();
        let formatted = format_sql(&source, Dialect::Postgres).unwrap_or_default();
        let format = started.elapsed();
        let started = Instant::now();
        let map = OffsetMap::new(&source, &formatted, Dialect::Postgres);
        let carried = map.carry(source.len() / 2);
        let mapping = started.elapsed();
        println!(
            "{lines} lines, {} bytes: format {format:?}, offsets {mapping:?} ({carried})",
            source.len()
        );
    }
}
