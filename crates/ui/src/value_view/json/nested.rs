//! JSON written inside JSON strings (docs/PROJECT.md 32.5): one level is opened at a time,
//! for display only.

use std::borrow::Cow;

use super::{Expect, Kind, Limits, Token, Tokens, check};
use crate::value_view::{LayoutError, Pacer, Stop};

/// Whether a string of `text`, itself JSON, holds JSON.
pub fn holds_json(text: &str, limits: &Limits, stop: Stop) -> bool {
    let mut tokens = Tokens::new(text);
    let mut pacer = Pacer::new(stop, limits.stop_check_bytes);
    let mut found = false;
    loop {
        if pacer.stopped_at(tokens.position) {
            return false;
        }
        match tokens.next_token() {
            Ok(Some(token)) => {
                found = found || inner(token, tokens.expect, limits, stop).is_some();
            }
            Ok(None) => return found,
            Err(_) => return false,
        }
    }
}

/// `text` with every string that holds JSON replaced by what it holds, or `None` when there
/// is none.
pub fn open_strings(
    text: &str,
    limits: &Limits,
    stop: Stop,
) -> Result<Option<String>, LayoutError> {
    let mut tokens = Tokens::new(text);
    let mut pacer = Pacer::new(stop, limits.stop_check_bytes);
    let mut output = String::new();
    let mut opened = false;
    loop {
        if pacer.stopped_at(tokens.position) {
            return Err(LayoutError::Stopped);
        }
        let token = match tokens.next_token() {
            Ok(Some(token)) => token,
            Ok(None) => return Ok(opened.then_some(output)),
            Err(_) => return Ok(None),
        };
        match inner(token, tokens.expect, limits, stop) {
            Some(content) => {
                opened = true;
                output.push_str(&content);
            }
            None => output.push_str(token.text),
        }
        if output.len() > limits.output_bytes {
            return Err(LayoutError::TooLarge);
        }
    }
}

/// What a string that is a value holds, when that is an object, an array or one more string.
fn inner(token: Token, after: Expect, limits: &Limits, stop: Stop) -> Option<String> {
    let is_key = matches!(after, Expect::Colon);
    if is_key || token.kind != Kind::Scalar || !token.text.starts_with('"') {
        return None;
    }
    let content = unescaped(token.text)?;
    let first = content.trim_start().chars().next();
    let may_be = matches!(first, Some('{' | '[' | '"'));
    (may_be && check(&content, limits, stop).is_ok()).then(|| content.into_owned())
}

/// The characters of a string token. `None` for a surrogate without its pair, which no text
/// can hold.
fn unescaped(token: &str) -> Option<Cow<'_, str>> {
    let body = token.get(1..token.len().checked_sub(1)?)?;
    if !body.contains('\\') {
        return Some(Cow::Borrowed(body));
    }
    let mut text = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find('\\') {
        text.push_str(&rest[..at]);
        let escape = *rest.as_bytes().get(at + 1)?;
        rest = &rest[at + 2..];
        text.push(match escape {
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => code_point(&mut rest)?,
            other => char::from(other),
        });
    }
    text.push_str(rest);
    Some(Cow::Owned(text))
}

/// The character of a `\u` escape whose digits start `rest`, with its pair if it needs one.
fn code_point(rest: &mut &str) -> Option<char> {
    let first = hex4(rest)?;
    if !(0xD800..0xDC00).contains(&first) {
        return char::from_u32(first);
    }
    *rest = rest.strip_prefix("\\u")?;
    let second = hex4(rest)?;
    let low = second.checked_sub(0xDC00).filter(|low| *low < 0x400)?;
    char::from_u32(0x1_0000 + ((first - 0xD800) << 10) + low)
}

fn hex4(rest: &mut &str) -> Option<u32> {
    let digits = rest.get(..4)?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    *rest = &rest[4..];
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(text: &str) -> Option<String> {
        open_strings(text, &Limits::default(), &|| false).unwrap()
    }

    #[test]
    fn strings_open_one_level_at_a_time_and_keys_stay() {
        let text = r#"{"{}":"{\"b\":\"[1.50]\"}","plain":"a {b}"}"#;

        let once = open(text).unwrap();
        assert_eq!(once, r#"{"{}":{"b":"[1.50]"},"plain":"a {b}"}"#);
        let twice = open(&once).unwrap();
        assert_eq!(twice, r#"{"{}":{"b":[1.50]},"plain":"a {b}"}"#);
        assert_eq!(open(&twice), None);
    }

    #[test]
    fn a_whole_value_that_is_a_string_opens_too() {
        assert_eq!(open(r#""{\"a\":1}""#).as_deref(), Some(r#"{"a":1}"#));
        assert_eq!(open(r#""{not json}""#), None);
        assert_eq!(open("not json"), None);
    }

    #[test]
    fn escapes_are_read_and_a_lone_surrogate_is_left_alone() {
        let text = r#"["[\"\ud83d\ude00\u00e9\n\"]"]"#;
        assert!(open(text).is_none_or(|opened| !opened.contains("\\u")));
        // @NOTE: written for the inner level the escape stays as it is; for the outer one,
        // the string cannot be read and stays whole.
        assert_eq!(
            open(r#"["[\"\\ud83d\"]"]"#).as_deref(),
            Some(r#"[["\ud83d"]]"#)
        );
        assert_eq!(open(r#"["[\"\ud83d\"]"]"#), None);
        assert_eq!(unescaped(r#""\ud83d""#), None);
        assert_eq!(unescaped(r#""\ud83d\ude00""#).as_deref(), Some("\u{1F600}"));
    }
}
