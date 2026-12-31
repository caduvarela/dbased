//! What a cell of the selection is, before any format writes it.

use std::borrow::Cow;

use dbased_commands::{DatabaseKind, Value};

use crate::service::csv::{float_text, hex_text};

/// What a column's type says about the values in it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::service) struct ColumnClass {
    pub number: bool,
    pub boolean: bool,
}

impl ColumnClass {
    /// Numbers align right in Markdown; a `tinyint(1)` is read as a boolean.
    pub fn is_numeric(self) -> bool {
        self.number && !self.boolean
    }
}

pub(in crate::service) fn column_class(kind: DatabaseKind, type_name: &str) -> ColumnClass {
    let name = type_name.to_ascii_uppercase();
    let (number, boolean) = match kind {
        DatabaseKind::Postgres => (
            matches!(
                name.as_str(),
                "INT2" | "INT4" | "INT8" | "OID" | "FLOAT4" | "FLOAT8" | "NUMERIC"
            ),
            name == "BOOL",
        ),
        DatabaseKind::MySql => {
            let base = name.trim_end_matches(" UNSIGNED");
            let number = matches!(
                base,
                "TINYINT"
                    | "SMALLINT"
                    | "MEDIUMINT"
                    | "INT"
                    | "BIGINT"
                    | "YEAR"
                    | "FLOAT"
                    | "DOUBLE"
                    | "DECIMAL"
            );
            (number || base == "BOOLEAN", base == "BOOLEAN")
        }
        // @NOTE: SQLite types are whatever was declared, so its affinity rules decide.
        DatabaseKind::Sqlite => {
            let has = |part: &str| name.contains(part);
            let boolean = has("BOOL");
            let number = ["INT", "REAL", "FLOA", "DOUB", "NUMERIC", "DECIMAL"]
                .iter()
                .any(|part| has(part));
            (number || boolean, boolean)
        }
    };
    ColumnClass { number, boolean }
}

/// Whether the text is `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?`, so it can be written
/// bare: `007` and `$1.00` are not numbers.
pub(in crate::service) fn is_number(text: &str) -> bool {
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let exponent_digits = |part: &str| digits(part.strip_prefix(['+', '-']).unwrap_or(part));
    digits(whole)
        && (whole == "0" || !whole.starts_with('0'))
        && fraction.is_none_or(digits)
        && exponent.is_none_or(exponent_digits)
}

/// Text typed into a cell counts as a number or a boolean only if the column's type is one and
/// the text fits it (docs/PROJECT.md 22.5).
pub(super) fn typed_value(text: &str, class: ColumnClass) -> Value {
    if class.boolean && matches!(text, "true" | "false") {
        return Value::Bool(text == "true");
    }
    if class.number && is_number(text) {
        return Value::Decimal(text.to_owned());
    }
    Value::Text(text.to_owned())
}

/// The value as text, CSV and Markdown show it; NULL is empty.
pub(super) fn plain_text(value: &Value) -> Cow<'_, str> {
    match value {
        Value::Null => Cow::Borrowed(""),
        Value::Bool(flag) => Cow::Borrowed(if *flag { "true" } else { "false" }),
        Value::Int(number) => Cow::Owned(number.to_string()),
        Value::Float(number) => Cow::Owned(float_text(*number)),
        Value::Bytes(bytes) => Cow::Owned(hex_text(bytes)),
        Value::Decimal(text)
        | Value::Text(text)
        | Value::Timestamp(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => Cow::Borrowed(text),
    }
}

/// The fewest bytes any format needs for the value.
pub(super) fn written_at_least(value: &Value) -> usize {
    match value {
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => 0,
        Value::Bytes(bytes) => bytes.len().saturating_mul(2),
        Value::Decimal(text)
        | Value::Text(text)
        | Value::Timestamp(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => text.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_numbers_are_numbers() {
        for text in ["0", "-0", "7", "-12", "1.50", "1e3", "1.5E-10", "2e+4"] {
            assert!(is_number(text), "{text}");
        }
        let others = [
            "", "-", "007", "+7", "1.", ".5", "1e", " 7", "7 ", "$1.00", "NaN", "inf",
        ];
        for text in others {
            assert!(!is_number(text), "{text}");
        }
    }

    #[test]
    fn typed_text_follows_the_column_type() {
        let number = column_class(DatabaseKind::Postgres, "NUMERIC");
        let boolean = column_class(DatabaseKind::Postgres, "bool");
        let text = column_class(DatabaseKind::Postgres, "TEXT");
        assert_eq!(typed_value("1.5", number), Value::Decimal("1.5".into()));
        assert_eq!(typed_value("007", number), Value::Text("007".into()));
        assert_eq!(typed_value("true", boolean), Value::Bool(true));
        assert_eq!(typed_value("yes", boolean), Value::Text("yes".into()));
        assert_eq!(typed_value("1", text), Value::Text("1".into()));
    }

    #[test]
    fn each_database_names_its_numbers() {
        let numeric = [
            (DatabaseKind::Postgres, "int8"),
            (DatabaseKind::MySql, "BIGINT UNSIGNED"),
            (DatabaseKind::Sqlite, "decimal(10,2)"),
            (DatabaseKind::Sqlite, "INTEGER"),
        ];
        for (kind, name) in numeric {
            assert!(column_class(kind, name).is_numeric(), "{name}");
        }
        assert!(!column_class(DatabaseKind::MySql, "BOOLEAN").is_numeric());
        assert!(!column_class(DatabaseKind::Postgres, "money").is_numeric());
    }
}
