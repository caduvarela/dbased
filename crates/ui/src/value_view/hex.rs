//! Bytes as rows of offset, hex and ASCII, one row at a time so that only what is on screen
//! is built.

use std::fmt::Write as _;

#[derive(Clone, PartialEq, Eq)]
pub struct HexRow {
    pub offset: String,
    pub hex: String,
    pub ascii: String,
}

pub fn row_count(length: usize, bytes_per_row: usize) -> usize {
    length.div_ceil(bytes_per_row.max(1))
}

/// `None` past the last row.
pub fn row(bytes: &[u8], index: usize, bytes_per_row: usize) -> Option<HexRow> {
    let bytes_per_row = bytes_per_row.max(1);
    let start = index.checked_mul(bytes_per_row)?;
    let rest = bytes.get(start..).filter(|rest| !rest.is_empty())?;
    let shown = &rest[..rest.len().min(bytes_per_row)];
    let mut hex = String::with_capacity(shown.len() * 3);
    for (position, byte) in shown.iter().enumerate() {
        if position > 0 {
            hex.push(' ');
        }
        push_hex(&mut hex, *byte);
    }
    let ascii = shown.iter().map(|byte| printable(*byte)).collect();
    Some(HexRow {
        offset: format!("{start:08X}"),
        hex,
        ascii,
    })
}

fn printable(byte: u8) -> char {
    if byte.is_ascii_graphic() || byte == b' ' {
        char::from(byte)
    } else {
        '.'
    }
}

fn push_hex(output: &mut String, byte: u8) {
    // @NOTE: writing to a String cannot fail.
    let _ = write!(output, "{byte:02x}");
}

/// Sixteen bytes written as a UUID; `None` for any other length.
pub fn uuid_text(bytes: &[u8]) -> Option<String> {
    if bytes.len() != 16 {
        return None;
    }
    let mut text = String::with_capacity(36);
    for (position, byte) in bytes.iter().enumerate() {
        if matches!(position, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        push_hex(&mut text, *byte);
    }
    Some(text)
}
