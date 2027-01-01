use dbased_commands::{EditValue, Value};

const MAX_BYTES_SHOWN: usize = 32;

/// A cell as the grid draws it: display-ready, nothing left to format at paint time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayCell {
    pub text: String,
    pub is_null: bool,
    /// Only the start of the value is in `text`.
    pub cut: bool,
}

/// `characters` is the most one cell draws (`cell_characters`); the full value stays in the
/// Core.
pub fn display_value(value: &Value, characters: usize) -> DisplayCell {
    match value {
        Value::Null => DisplayCell {
            text: "NULL".to_string(),
            is_null: true,
            cut: false,
        },
        Value::Bool(flag) => text_cell(flag.to_string()),
        Value::Int(number) => text_cell(number.to_string()),
        Value::Float(number) => text_cell(number.to_string()),
        Value::Bytes(bytes) => DisplayCell {
            cut: bytes.len() > MAX_BYTES_SHOWN,
            ..text_cell(hex_preview(bytes))
        },
        Value::Decimal(text)
        | Value::Text(text)
        | Value::Timestamp(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => long_cell(text, characters),
    }
}

/// A value as the clipboard takes it: whole, and NULL as empty text.
pub fn copy_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(flag) => flag.to_string(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => number.to_string(),
        Value::Bytes(bytes) => hex(bytes),
        Value::Decimal(text)
        | Value::Text(text)
        | Value::Timestamp(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => text.clone(),
    }
}

/// A staged value as the grid draws it.
pub fn display_edit_value(value: &EditValue, characters: usize) -> DisplayCell {
    match value {
        EditValue::Null => DisplayCell {
            text: "NULL".to_string(),
            is_null: true,
            cut: false,
        },
        EditValue::Default => DisplayCell {
            text: "DEFAULT".to_string(),
            is_null: true,
            cut: false,
        },
        EditValue::Text(text) => long_cell(text, characters),
    }
}

fn long_cell(text: &str, characters: usize) -> DisplayCell {
    DisplayCell {
        cut: text.chars().nth(characters).is_some(),
        ..text_cell(single_line(text, characters))
    }
}

fn text_cell(text: String) -> DisplayCell {
    DisplayCell {
        text,
        is_null: false,
        cut: false,
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::from("\\x");
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

fn hex_preview(bytes: &[u8]) -> String {
    let mut text = hex(&bytes[..bytes.len().min(MAX_BYTES_SHOWN)]);
    if bytes.len() > MAX_BYTES_SHOWN {
        text.push('…');
    }
    text
}

fn single_line(text: &str, characters: usize) -> String {
    let mut shown: String = text
        .chars()
        .take(characters)
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    if text.chars().count() > characters {
        shown.push('…');
    }
    shown
}

/// Whether a column of this database type is right-aligned.
pub fn is_numeric_type(type_name: &str) -> bool {
    let lowered = type_name.to_ascii_lowercase();
    const NUMERIC_PREFIXES: [&str; 12] = [
        "int",
        "bigint",
        "smallint",
        "tinyint",
        "mediumint",
        "serial",
        "numeric",
        "decimal",
        "float",
        "double",
        "real",
        "money",
    ];
    NUMERIC_PREFIXES
        .iter()
        .any(|prefix| lowered.starts_with(prefix))
}

/// What a column's values are, as far as their icon and color tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Number,
    DateTime,
    Boolean,
    Json,
    Text,
    Other,
}

/// Reads the type name of any of the three databases; arrays are none of the kinds.
pub fn value_kind(type_name: &str) -> ValueKind {
    let lowered = type_name.to_ascii_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| lowered.starts_with(prefix));
    if lowered.ends_with("[]") {
        return ValueKind::Other;
    }
    // @NOTE: before the numbers, which "interval" would pass for by its first letters.
    if starts(&["date", "time", "interval", "year"]) {
        return ValueKind::DateTime;
    }
    if starts(&["bool"]) {
        return ValueKind::Boolean;
    }
    if is_numeric_type(type_name) {
        return ValueKind::Number;
    }
    if starts(&["json"]) {
        return ValueKind::Json;
    }
    let texts = [
        "char",
        "varchar",
        "text",
        "tinytext",
        "mediumtext",
        "longtext",
        "bpchar",
        "name",
        "citext",
        "character",
    ];
    if starts(&texts) {
        return ValueKind::Text;
    }
    ValueKind::Other
}

/// `1234567` becomes `1,234,567`, or `1.234.567` in Portuguese.
pub fn format_count(count: u64) -> String {
    let digits = count.to_string();
    let mut grouped = String::new();
    for (position, digit) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position).is_multiple_of(3) {
            grouped.push(if portuguese() { '.' } else { ',' });
        }
        grouped.push(digit);
    }
    grouped
}

pub fn portuguese() -> bool {
    crate::i18n::current() == crate::i18n::PORTUGUESE
}

/// `1536` becomes `1.5 KiB`.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut size = bytes as f64 / 1024.0;
    let mut unit = 0;
    while size >= 1024.0 && unit + 1 < UNITS.len() {
        size /= 1024.0;
        unit += 1;
    }
    let mut number = format!("{size:.1}");
    if portuguese() {
        number = number.replace('.', ",");
    }
    format!("{number} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHARACTERS: usize = 512;

    #[test]
    fn null_is_flagged_and_spelled_out() {
        let cell = display_value(&Value::Null, CHARACTERS);
        assert!(cell.is_null);
        assert_eq!(cell.text, "NULL");
    }

    #[test]
    fn text_with_newlines_stays_on_one_line() {
        let cell = display_value(&Value::Text("a\nb\tc".to_string()), CHARACTERS);
        assert_eq!(cell.text, "a b c");
        assert!(!cell.is_null);
    }

    #[test]
    fn long_text_is_cut() {
        let cell = display_value(&Value::Text("x".repeat(CHARACTERS + 10)), CHARACTERS);
        assert_eq!(cell.text.chars().count(), CHARACTERS + 1);
        assert!(cell.text.ends_with('…'));
    }

    #[test]
    fn bytes_show_a_hex_prefix() {
        assert_eq!(
            display_value(&Value::Bytes(vec![0, 255]), CHARACTERS).text,
            "\\x00ff"
        );
        let long = display_value(&Value::Bytes(vec![1; 40]), CHARACTERS).text;
        assert!(long.ends_with('…'));
    }

    #[test]
    fn a_copied_value_is_whole_and_null_is_empty() {
        let long = "a\n".repeat(CHARACTERS);
        assert_eq!(copy_text(&Value::Text(long.clone())), long);
        assert_eq!(copy_text(&Value::Null), "");
        assert_eq!(
            copy_text(&Value::Bytes(vec![1; 40])),
            format!("\\x{}", "01".repeat(40))
        );
    }

    #[test]
    fn numeric_types_are_recognised() {
        assert!(is_numeric_type("bigint"));
        assert!(is_numeric_type("double precision"));
        assert!(is_numeric_type("NUMERIC"));
        assert!(!is_numeric_type("text"));
        assert!(!is_numeric_type("timestamp"));
    }

    #[test]
    fn counts_get_thousands_separators() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1_000), "1,000");
        assert_eq!(format_count(5_000_000), "5,000,000");
    }

    #[test]
    fn byte_counts_use_binary_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }

    #[test]
    fn the_type_names_of_each_database_tell_their_kind() {
        let kinds = [
            ("INT8", ValueKind::Number),
            ("BIGINT UNSIGNED", ValueKind::Number),
            ("numeric(10,2)", ValueKind::Number),
            ("TIMESTAMPTZ", ValueKind::DateTime),
            ("interval", ValueKind::DateTime),
            ("BOOLEAN", ValueKind::Boolean),
            ("jsonb", ValueKind::Json),
            ("VARCHAR", ValueKind::Text),
            ("uuid", ValueKind::Other),
            ("INT4[]", ValueKind::Other),
        ];

        for (name, kind) in kinds {
            assert_eq!(value_kind(name), kind, "{name}");
        }
    }
}
