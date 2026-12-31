//! Base64 (both alphabets) and `data:` URLs.

use super::{Limits, Pacer, Stop};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    NotBase64,
    TooLarge,
    Stopped,
}

/// What a text of the right characters and length is made of.
struct Shape {
    /// Characters that carry data: no padding, no line breaks.
    data_characters: usize,
    padding: usize,
    url_safe: bool,
}

fn shape(text: &str) -> Option<Shape> {
    let (mut data_characters, mut padding) = (0usize, 0usize);
    let (mut standard, mut url_safe) = (false, false);
    for byte in text.bytes() {
        match byte {
            b'\r' | b'\n' => continue,
            b'=' => {
                padding += 1;
                continue;
            }
            _ if padding > 0 => return None,
            b'+' | b'/' => standard = true,
            b'-' | b'_' => url_safe = true,
            _ if byte.is_ascii_alphanumeric() => {}
            _ => return None,
        }
        data_characters += 1;
    }
    let remainder = data_characters % 4;
    let padded_right = match padding {
        0 => remainder != 1,
        1 => remainder == 3,
        2 => remainder == 2,
        _ => false,
    };
    let right = padded_right && data_characters > 0 && !(standard && url_safe);
    right.then_some(Shape {
        data_characters,
        padding,
        url_safe,
    })
}

/// Whether a text is long and regular enough to be tried without being asked. What it
/// decodes to decides the rest.
pub fn is_candidate(text: &str, limits: &Limits) -> bool {
    let Some(shape) = shape(text) else {
        return false;
    };
    let length = shape.data_characters + shape.padding;
    // @NOTE: only the URL-safe form is commonly written without its padding.
    let complete = shape.url_safe || length % 4 == 0;
    complete && length >= limits.base64_min_chars
}

fn sextet(byte: u8) -> Option<u32> {
    let value = match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' | b'-' => 62,
        b'/' | b'_' => 63,
        _ => return None,
    };
    Some(u32::from(value))
}

pub fn decode(text: &str, limits: &Limits, stop: Stop) -> Result<Vec<u8>, DecodeError> {
    let shape = shape(text).ok_or(DecodeError::NotBase64)?;
    let tail = (shape.data_characters % 4).saturating_sub(1);
    let length = shape.data_characters / 4 * 3 + tail;
    if length > limits.output_bytes {
        return Err(DecodeError::TooLarge);
    }
    let mut output = Vec::with_capacity(length);
    let mut pacer = Pacer::new(stop, limits.stop_check_bytes);
    let (mut bits, mut count) = (0u32, 0u32);
    for (position, byte) in text.bytes().enumerate() {
        if pacer.stopped_at(position) {
            return Err(DecodeError::Stopped);
        }
        let Some(value) = sextet(byte) else {
            continue;
        };
        bits = (bits << 6) | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            // @NOTE: the cast keeps the low byte; higher bits were already written.
            output.push((bits >> count) as u8);
        }
    }
    Ok(output)
}

/// A `data:` URL, taken apart. Its media type is not kept: what it holds decides.
pub struct DataUrl<'a> {
    pub is_base64: bool,
    pub payload: &'a str,
}

pub fn data_url<'a>(text: &'a str, limits: &Limits) -> Option<DataUrl<'a>> {
    let scheme = text.get(..5)?;
    if !scheme.eq_ignore_ascii_case("data:") {
        return None;
    }
    let rest = &text[5..];
    let header_length = rest
        .bytes()
        .take(limits.data_url_header_bytes)
        .position(|byte| byte == b',')?;
    let header = &rest[..header_length];
    if header.bytes().any(|byte| byte.is_ascii_control()) {
        return None;
    }
    let marker = header.len().checked_sub(";base64".len());
    let is_base64 = marker
        .and_then(|start| header.get(start..))
        .is_some_and(|end| end.eq_ignore_ascii_case(";base64"));
    Some(DataUrl {
        is_base64,
        payload: &rest[header_length + 1..],
    })
}

impl DataUrl<'_> {
    pub fn decode(&self, limits: &Limits, stop: Stop) -> Result<Vec<u8>, DecodeError> {
        if self.is_base64 {
            return decode(self.payload, limits, stop);
        }
        percent_decode(self.payload, limits, stop)
    }
}

/// A `%` that opens no escape is kept as written.
fn percent_decode(text: &str, limits: &Limits, stop: Stop) -> Result<Vec<u8>, DecodeError> {
    let bytes = text.as_bytes();
    let mut output = Vec::new();
    let mut pacer = Pacer::new(stop, limits.stop_check_bytes);
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        if pacer.stopped_at(at) {
            return Err(DecodeError::Stopped);
        }
        let digit = |offset: usize| {
            let digit = bytes.get(at + offset)?;
            char::from(*digit).to_digit(16)
        };
        match (byte, digit(1), digit(2)) {
            (b'%', Some(high), Some(low)) => {
                // @NOTE: two hex digits always fit a byte.
                output.push((high * 16 + low) as u8);
                at += 3;
            }
            _ => {
                output.push(byte);
                at += 1;
            }
        }
        if output.len() > limits.output_bytes {
            return Err(DecodeError::TooLarge);
        }
    }
    Ok(output)
}
