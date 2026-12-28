use dbased_commands::{Parameter, ParameterKind, ParameterText, ParameterValue};

use super::*;

fn one(name: &str, value: &str, kind: ParameterKind) -> Parameter {
    Parameter {
        name: name.to_owned(),
        value: ParameterValue::One(ParameterText {
            text: SecretString::from(value),
            kind,
        }),
        secret: false,
    }
}

fn described(value: &BoundValue) -> String {
    match value {
        BoundValue::Null => "null".to_owned(),
        BoundValue::Text(text) => format!("text {}", text.expose_secret()),
        BoundValue::Integer(number) => format!("integer {number}"),
        BoundValue::Unsigned(number) => format!("unsigned {number}"),
        BoundValue::Float(number) => format!("float {number:?}"),
        BoundValue::Decimal {
            precision, scale, ..
        } => format!("decimal {precision},{scale}"),
    }
}

fn sent(statement: &str, dialect: Dialect, value: &str, kind: ParameterKind) -> Option<String> {
    let bound = bind_values(statement, dialect, &[one(":a", value, kind)]).ok()?;
    Some(described(&bound?.values[0]))
}

#[test]
fn sqlite_takes_a_number_only_when_it_writes_it_so() {
    for (value, expected) in [
        ("7", "integer 7"),
        ("-7", "integer -7"),
        ("1.5", "float 1.5"),
        ("1.0", "float 1.0"),
        ("007", "text 007"),
        ("1.50", "text 1.50"),
        ("+1", "text +1"),
        (" 7", "text  7"),
        ("inf", "text inf"),
        ("9223372036854775808", "text 9223372036854775808"),
    ] {
        let found = sent(
            "select :a",
            Dialect::Sqlite,
            value,
            ParameterKind::Automatic,
        );
        assert_eq!(found.as_deref(), Some(expected), "{value}");
    }
}

#[test]
fn mysql_takes_text_but_a_number_after_limit() {
    let automatic = ParameterKind::Automatic;
    let found = |statement, value| sent(statement, Dialect::MySql, value, automatic);

    assert_eq!(found("select :a", "7").as_deref(), Some("text 7"));
    assert_eq!(
        found("select 1 limit :a", "7").as_deref(),
        Some("unsigned 7")
    );
    assert_eq!(
        found("select 1 limit 2 offset :a", "0").as_deref(),
        Some("unsigned 0")
    );
    assert_eq!(found("select 1 limit :a", "seven"), None);
}

#[test]
fn a_mysql_number_keeps_every_digit() {
    for (value, expected) in [
        ("9007199254740993", Some("integer 9007199254740993")),
        (
            "18446744073709551615",
            Some("unsigned 18446744073709551615"),
        ),
        ("18446744073709551616", Some("decimal 20,0")),
        ("-0.050", Some("decimal 3,3")),
        (".5", Some("decimal 1,1")),
        ("1e3", Some("float 1000.0")),
        ("1,5", None),
        ("", None),
        (".", None),
        ("abc", None),
    ] {
        let found = sent("select :a", Dialect::MySql, value, ParameterKind::Number);
        assert_eq!(found.as_deref(), expected, "{value}");
    }
}

#[test]
fn a_zero_byte_is_refused_on_every_database() {
    for dialect in [Dialect::Postgres, Dialect::MySql, Dialect::Sqlite] {
        let value = one(":a", "a\0b", ParameterKind::Automatic);

        let refused = bind_values("select :a", dialect, &[value]);

        assert!(
            matches!(&refused, Err(CoreError::ParameterInvalid(name)) if name == ":a"),
            "{dialect:?}"
        );
    }
}

#[test]
fn a_statement_without_names_binds_nothing() {
    let bound = bind_values("select 'a:b', ?", Dialect::Sqlite, &[]);

    assert!(matches!(bound, Ok(None)));
}
