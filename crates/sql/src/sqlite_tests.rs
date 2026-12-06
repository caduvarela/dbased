use crate::tests::{kinds, params, significant, split};
use crate::*;
use Dialect::Sqlite;
use TokenKind as K;

#[test]
fn single_quoted_strings_double_the_quote_and_ignore_backslashes() {
    assert_eq!(
        significant(r"'it''s' 'a\' x", Sqlite),
        vec![
            (K::String, "'it''s'".into()),
            (K::String, r"'a\'".into()),
            (K::Word, "x".into())
        ]
    );
    // No `E''` strings.
    assert_eq!(kinds("E'a'", Sqlite), vec![K::Word, K::String]);
}

#[test]
fn double_quote_backtick_and_bracket_identifiers() {
    assert_eq!(
        significant("\"a\"\"b\" `c``d` [e ;'\"] x", Sqlite),
        vec![
            (K::QuotedIdentifier, "\"a\"\"b\"".into()),
            (K::QuotedIdentifier, "`c``d`".into()),
            (K::QuotedIdentifier, "[e ;'\"]".into()),
            (K::Word, "x".into())
        ]
    );
    // The first `]` closes a bracket identifier; a stray one starts nothing.
    assert_eq!(kinds("[a]]", Sqlite), vec![K::QuotedIdentifier, K::Unknown]);
    for unterminated in ["[a; b", "\"a; b", "`a; b", "'a; b"] {
        assert_eq!(significant(unterminated, Sqlite).len(), 1, "{unterminated}");
    }
}

#[test]
fn comments_do_not_nest_and_run_to_the_end_when_unterminated() {
    assert_eq!(
        significant("/* a /* b */ c", Sqlite),
        vec![
            (K::BlockComment, "/* a /* b */".into()),
            (K::Word, "c".into())
        ]
    );
    assert_eq!(kinds("/* a ; select 1", Sqlite), vec![K::BlockComment]);
    assert_eq!(kinds("/*! x */", Sqlite), vec![K::BlockComment]);
    assert_eq!(kinds("a --b", Sqlite), vec![K::Word, K::LineComment]);
    assert_eq!(kinds("# x", Sqlite), vec![K::Unknown, K::Word]);
}

#[test]
fn blob_literals() {
    assert_eq!(
        significant("X'53514C' x'ab' xy'", Sqlite)[..3],
        [
            (K::String, "X'53514C'".into()),
            (K::String, "x'ab'".into()),
            (K::Word, "xy".into())
        ]
    );
    // A blob has no doubled-quote escape.
    assert_eq!(kinds("x'a''b'", Sqlite), vec![K::String, K::String]);
    assert_eq!(kinds("x'ab", Sqlite), vec![K::String]);
    assert_eq!(kinds("x + 1", Sqlite)[0], K::Word);
}

#[test]
fn numbers() {
    let source = "1 1.5 .5 1. 1.e5 2E-3 0x1F 0Xab 1_000";
    let found = significant(source, Sqlite);
    assert!(found.iter().all(|(kind, _)| *kind == K::Number));
    let texts: Vec<&str> = found.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(texts, source.split(' ').collect::<Vec<_>>());
    assert_eq!(
        kinds("0x1E+5", Sqlite),
        vec![K::Number, K::Operator, K::Number]
    );
}

#[test]
fn parameter_forms() {
    let source = "select ?, ?12, :a, @b, $c, :1, $ns::v(key), :é";
    assert_eq!(
        params(source, Sqlite),
        vec!["?", "?12", ":a", "@b", "$c", ":1", "$ns::v(key)", ":é"]
    );
    let found = find_parameters(source, Sqlite);
    assert_eq!(found[0].kind, ParameterKind::Anonymous);
    assert_eq!(found[1].kind, ParameterKind::Numbered);
    assert_eq!(found[1].name(source), None);
    assert_eq!(found[3].kind, ParameterKind::Named);
    assert_eq!(found[3].name(source), Some("b"));
    assert_eq!(found[4].name(source), Some("c"));
}

#[test]
fn parameters_are_ignored_inside_quotes_and_comments() {
    let source = "select ':a ?', \"@b\", `$c`, [?1], x'?' -- :d\n/* @e */";
    assert!(params(source, Sqlite).is_empty());
}

#[test]
fn incomplete_parameter_prefixes_are_not_parameters() {
    assert!(params(": @ $ :: $a(b c)", Sqlite).is_empty());
    assert!(params("$a(", Sqlite).is_empty());
}

#[test]
fn operators() {
    let found = significant("a->>'k' == b != c <@d || e<:f", Sqlite);
    let operators: Vec<&str> = found
        .iter()
        .filter(|(kind, _)| *kind == K::Operator)
        .map(|(_, text)| text.as_str())
        .collect();
    assert_eq!(operators, vec!["->>", "==", "!=", "<", "||", "<"]);
    assert_eq!(params("a<@d", Sqlite), vec!["@d"]);
}

#[test]
fn there_are_no_dollar_quotes() {
    assert_eq!(split("select $$; select 2", Sqlite).len(), 2);
    // `$` is a name character, so `$$a` is one variable.
    assert_eq!(params("$$a", Sqlite), vec!["$$a"]);
    assert_eq!(kinds("a$b", Sqlite), vec![K::Word]);
}

#[test]
fn byte_order_mark_is_whitespace() {
    assert_eq!(kinds("\u{feff}select", Sqlite), vec![K::Word]);
}

#[test]
fn there_is_no_delimiter_directive() {
    assert_eq!(
        split("DELIMITER //\nselect 1; select 2", Sqlite),
        vec!["DELIMITER //\nselect 1", "select 2"]
    );
}
