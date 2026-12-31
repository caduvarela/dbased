//! What the value viewer asks of the Core (docs/PROJECT.md Part 23): one cell, whole or cut,
//! and saving what it holds.

use std::borrow::Cow;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::{ResultId, Value};

/// A cell, or its first bytes. Text is cut between characters.
#[derive(Clone, PartialEq)]
pub struct ValuePart {
    pub value: Value,
    /// The size of the whole stored value.
    pub total_bytes: u64,
}

impl ValuePart {
    /// The first `limit` bytes of `value`.
    pub fn of(value: &Value, limit: u64) -> Self {
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        Self {
            value: shortened(value, limit),
            total_bytes: stored_length(value),
        }
    }

    pub fn is_cut(&self) -> bool {
        stored_length(&self.value) < self.total_bytes
    }
}

// @NOTE: values are never logged, so only sizes are printed.
impl fmt::Debug for ValuePart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ValuePart")
            .field("length", &stored_length(&self.value))
            .field("total_bytes", &self.total_bytes)
            .finish()
    }
}

/// What a save writes.
#[derive(Clone, PartialEq)]
pub enum SaveSource {
    /// The stored value, whole.
    Cell {
        result: ResultId,
        row: u64,
        column: u32,
    },
    /// Decoded, or staged.
    Bytes(Arc<[u8]>),
}

impl fmt::Debug for SaveSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cell {
                result,
                row,
                column,
            } => formatter
                .debug_struct("Cell")
                .field("result", result)
                .field("row", row)
                .field("column", column)
                .finish(),
            Self::Bytes(bytes) => formatter
                .debug_struct("Bytes")
                .field("length", &bytes.len())
                .finish(),
        }
    }
}

/// The only kinds the system's application is asked to open: nothing that can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenAs {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
    Tiff,
    Pdf,
    Text,
}

impl OpenAs {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
            Self::Pdf => "pdf",
            Self::Text => "txt",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveTarget {
    File(PathBuf),
    /// A copy for the system's application; `name` without an extension.
    Opened {
        name: String,
        kind: OpenAs,
    },
}

/// The bytes a value is saved as: bytes as they are, anything else as its UTF-8 text. `None`
/// for NULL, which has none.
pub fn stored_bytes(value: &Value) -> Option<Cow<'_, [u8]>> {
    let bytes = match value {
        Value::Null => return None,
        Value::Bool(value) => Cow::Owned(value.to_string().into_bytes()),
        Value::Int(value) => Cow::Owned(value.to_string().into_bytes()),
        Value::Float(value) => Cow::Owned(value.to_string().into_bytes()),
        Value::Bytes(bytes) => Cow::Borrowed(bytes.as_slice()),
        Value::Decimal(text)
        | Value::Text(text)
        | Value::Timestamp(text)
        | Value::Date(text)
        | Value::Time(text)
        | Value::Uuid(text)
        | Value::Json(text)
        | Value::Unknown(text) => Cow::Borrowed(text.as_bytes()),
    };
    Some(bytes)
}

fn stored_length(value: &Value) -> u64 {
    stored_bytes(value).map_or(0, |bytes| bytes.len() as u64)
}

/// A copy of `value` with its text or bytes cut at `limit`, without copying the rest.
pub fn shortened(value: &Value, limit: usize) -> Value {
    let text = |text: &str| {
        let mut end = limit.min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text[..end].to_string()
    };
    match value {
        Value::Bytes(bytes) => Value::Bytes(bytes[..limit.min(bytes.len())].to_vec()),
        Value::Decimal(value) => Value::Decimal(text(value)),
        Value::Text(value) => Value::Text(text(value)),
        Value::Timestamp(value) => Value::Timestamp(text(value)),
        Value::Date(value) => Value::Date(text(value)),
        Value::Time(value) => Value::Time(text(value)),
        Value::Uuid(value) => Value::Uuid(text(value)),
        Value::Json(value) => Value::Json(text(value)),
        Value::Unknown(value) => Value::Unknown(text(value)),
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => value.clone(),
    }
}

/// The name offered for a saved value: `<table or result>_<column>_<row>`, without what
/// Windows refuses in a file name.
pub fn file_stem(source: &str, column: &str, row: u64) -> String {
    safe_file_stem(&format!("{source}_{column}_{row}"))
}

/// The longest stem in bytes; file systems stop at 255 with the extension.
const STEM_BYTES: usize = 150;
const RESERVED_NAMES: [&str; 30] = [
    "con",
    "prn",
    "aux",
    "nul",
    "com1",
    "com2",
    "com3",
    "com4",
    "com5",
    "com6",
    "com7",
    "com8",
    "com9",
    "lpt1",
    "lpt2",
    "lpt3",
    "lpt4",
    "lpt5",
    "lpt6",
    "lpt7",
    "lpt8",
    "lpt9",
    "com\u{b9}",
    "com\u{b2}",
    "com\u{b3}",
    "lpt\u{b9}",
    "lpt\u{b2}",
    "lpt\u{b3}",
    "conin$",
    "conout$",
];

/// One path component that every system takes, whatever `name` holds.
pub fn safe_file_stem(name: &str) -> String {
    let refused = |character: char| {
        character.is_control()
            || matches!(character, '<' | '>' | ':' | '"' | '/' | '\\' | '|')
            || matches!(character, '?' | '*')
    };
    let replaced: String = name
        .chars()
        .map(|character| if refused(character) { '_' } else { character })
        .collect();
    let mut end = STEM_BYTES.min(replaced.len());
    while !replaced.is_char_boundary(end) {
        end -= 1;
    }
    // @NOTE: a leading dot hides the file; Windows drops trailing dots and spaces.
    let trimmed = replaced[..end].trim_matches(['.', ' ']);
    if trimmed.is_empty() {
        return "value".to_string();
    }
    let before_dot = trimmed.split('.').next().unwrap_or_default().trim_end();
    let reserved = RESERVED_NAMES
        .iter()
        .any(|reserved| before_dot.eq_ignore_ascii_case(reserved));
    if reserved {
        return format!("_{trimmed}");
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_cut_between_characters() {
        let part = ValuePart::of(&Value::Text("ab😀cd".to_string()), 4);

        assert_eq!(part.value, Value::Text("ab".to_string()));
        assert_eq!(part.total_bytes, 8);
        assert!(part.is_cut());
    }

    #[test]
    fn a_value_within_the_limit_is_whole() {
        let value = Value::Bytes(vec![1; 10]);
        let part = ValuePart::of(&value, 10);

        assert_eq!(part.value, value);
        assert!(!part.is_cut());
        assert!(!ValuePart::of(&Value::Int(1234), 1).is_cut());
    }

    #[test]
    fn debug_prints_sizes_only() {
        let part = ValuePart::of(&Value::Text("secret".to_string()), 100);
        let bytes = SaveSource::Bytes(Arc::from(&b"secret"[..]));

        assert!(!format!("{part:?} {bytes:?}").contains("secret"));
    }

    #[test]
    fn a_name_is_one_harmless_component() {
        assert_eq!(file_stem("orders", "payload", 3), "orders_payload_3");
        assert_eq!(safe_file_stem("../x"), "_x");
        assert_eq!(
            safe_file_stem("a/b\\c:d*e?f\"g<h>i|j\nk"),
            "a_b_c_d_e_f_g_h_i_j_k"
        );
        assert_eq!(safe_file_stem("CON"), "_CON");
        assert_eq!(safe_file_stem("com1.tar"), "_com1.tar");
        assert_eq!(safe_file_stem(" .. "), "value");
        assert_eq!(safe_file_stem("name. "), "name");
        assert!(safe_file_stem(&"é".repeat(500)).len() <= STEM_BYTES);
    }
}
