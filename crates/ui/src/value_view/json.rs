//! JSON read as tokens, never as a tree: numbers, escapes, key order and repeated keys stay
//! exactly as stored, and only the space between tokens changes.

mod nested;

pub use nested::{holds_json, open_strings};

use super::{LayoutError, Limits, Pacer, Position, Stop};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    OpenObject,
    CloseObject,
    OpenArray,
    CloseArray,
    Comma,
    Colon,
    /// A string, number, `true`, `false` or `null`.
    Scalar,
}

#[derive(Clone, Copy)]
struct Token<'a> {
    kind: Kind,
    text: &'a str,
}

#[derive(Clone, Copy)]
enum Expect {
    Value,
    /// After `[`.
    ValueOrClose,
    Key,
    /// After `{`.
    KeyOrClose,
    Colon,
    CommaOrClose,
    End,
}

/// The tokens of a text, checked against the grammar. Open containers live on the heap.
struct Tokens<'a> {
    text: &'a str,
    position: usize,
    expect: Expect,
    /// `true` for an object, `false` for an array.
    open: Vec<bool>,
}

impl<'a> Tokens<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            position: 0,
            expect: Expect::Value,
            open: Vec::new(),
        }
    }

    fn depth(&self) -> usize {
        self.open.len()
    }

    fn skip_space(&mut self) {
        let bytes = self.text.as_bytes();
        while matches!(bytes.get(self.position), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.position += 1;
        }
    }

    /// `Ok(None)` once the whole text has been read as one value; `Err` carries the byte
    /// where it stops being JSON.
    fn next_token(&mut self) -> Result<Option<Token<'a>>, usize> {
        self.skip_space();
        let start = self.position;
        let Some(&byte) = self.text.as_bytes().get(start) else {
            return match self.expect {
                Expect::End => Ok(None),
                _ => Err(start),
            };
        };
        let kind = self.accept(byte)?;
        let end = match kind {
            Kind::Scalar => scalar_end(self.text.as_bytes(), start)?,
            _ => start + 1,
        };
        self.position = end;
        let text = &self.text[start..end];
        Ok(Some(Token { kind, text }))
    }

    /// Moves the grammar on by the token that starts with `byte`.
    fn accept(&mut self, byte: u8) -> Result<Kind, usize> {
        let at = self.position;
        match (self.expect, byte) {
            (Expect::Value | Expect::ValueOrClose, b'{') => {
                self.open.push(true);
                self.expect = Expect::KeyOrClose;
                Ok(Kind::OpenObject)
            }
            (Expect::Value | Expect::ValueOrClose, b'[') => {
                self.open.push(false);
                self.expect = Expect::ValueOrClose;
                Ok(Kind::OpenArray)
            }
            (Expect::ValueOrClose, b']') => Ok(self.close(Kind::CloseArray)),
            (Expect::KeyOrClose, b'}') => Ok(self.close(Kind::CloseObject)),
            (Expect::Key | Expect::KeyOrClose, b'"') => {
                self.expect = Expect::Colon;
                Ok(Kind::Scalar)
            }
            (
                Expect::Value | Expect::ValueOrClose,
                b'"' | b'-' | b'0'..=b'9' | b't' | b'f' | b'n',
            ) => {
                self.expect = self.after_value();
                Ok(Kind::Scalar)
            }
            (Expect::Colon, b':') => {
                self.expect = Expect::Value;
                Ok(Kind::Colon)
            }
            (Expect::CommaOrClose, b',') => {
                let in_object = self.open.last() == Some(&true);
                self.expect = if in_object {
                    Expect::Key
                } else {
                    Expect::Value
                };
                Ok(Kind::Comma)
            }
            (Expect::CommaOrClose, b'}') if self.open.last() == Some(&true) => {
                Ok(self.close(Kind::CloseObject))
            }
            (Expect::CommaOrClose, b']') if self.open.last() == Some(&false) => {
                Ok(self.close(Kind::CloseArray))
            }
            _ => Err(at),
        }
    }

    fn close(&mut self, kind: Kind) -> Kind {
        self.open.pop();
        self.expect = self.after_value();
        kind
    }

    fn after_value(&self) -> Expect {
        if self.open.is_empty() {
            Expect::End
        } else {
            Expect::CommaOrClose
        }
    }
}

/// The end of the string, number or word that starts at `start`, or where it goes wrong.
fn scalar_end(bytes: &[u8], start: usize) -> Result<usize, usize> {
    match bytes[start] {
        b'"' => string_end(bytes, start),
        b't' => word_end(bytes, start, b"true"),
        b'f' => word_end(bytes, start, b"false"),
        b'n' => word_end(bytes, start, b"null"),
        _ => number_end(bytes, start),
    }
}

fn word_end(bytes: &[u8], start: usize, word: &[u8]) -> Result<usize, usize> {
    if bytes[start..].starts_with(word) {
        Ok(start + word.len())
    } else {
        Err(start)
    }
}

// @NOTE: an escape is only checked for shape, so a lone surrogate is kept as written.
fn string_end(bytes: &[u8], start: usize) -> Result<usize, usize> {
    let mut at = start + 1;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'"' => return Ok(at + 1),
            b'\\' => at = escape_end(bytes, at)?,
            0..=0x1F => return Err(at),
            _ => at += 1,
        }
    }
    Err(at)
}

fn escape_end(bytes: &[u8], backslash: usize) -> Result<usize, usize> {
    match bytes.get(backslash + 1) {
        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => Ok(backslash + 2),
        Some(b'u') => {
            let digits = bytes.get(backslash + 2..backslash + 6);
            let is_hex = digits.is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit));
            if is_hex {
                Ok(backslash + 6)
            } else {
                Err(backslash)
            }
        }
        _ => Err(backslash),
    }
}

fn number_end(bytes: &[u8], start: usize) -> Result<usize, usize> {
    let mut at = start;
    if bytes.get(at) == Some(&b'-') {
        at += 1;
    }
    at = match bytes.get(at) {
        Some(b'0') => at + 1,
        _ => digits_end(bytes, at)?,
    };
    if bytes.get(at) == Some(&b'.') {
        at = digits_end(bytes, at + 1)?;
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        at += 1;
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        at = digits_end(bytes, at)?;
    }
    Ok(at)
}

/// One digit at least.
fn digits_end(bytes: &[u8], start: usize) -> Result<usize, usize> {
    let rest = bytes.get(start..).unwrap_or_default();
    let count = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if count == 0 {
        Err(start)
    } else {
        Ok(start + count)
    }
}

/// Whether the whole text is one JSON value, however deep.
pub fn check(text: &str, limits: &Limits, stop: Stop) -> Result<(), LayoutError> {
    let mut tokens = Tokens::new(text);
    let mut pacer = Pacer::new(stop, limits.stop_check_bytes);
    loop {
        if pacer.stopped_at(tokens.position) {
            return Err(LayoutError::Stopped);
        }
        match tokens.next_token() {
            Ok(Some(_)) => {}
            Ok(None) => return Ok(()),
            Err(offset) => {
                return Err(LayoutError::NotWellFormed(Position::of(text, offset)));
            }
        }
    }
}

/// Whether the text is a whole JSON object or array, the only JSON taken from plain text.
pub fn is_document(text: &str, limits: &Limits, stop: Stop) -> bool {
    let first = text
        .bytes()
        .find(|byte| !matches!(byte, b' ' | b'\t' | b'\n' | b'\r'));
    matches!(first, Some(b'{' | b'[')) && check(text, limits, stop).is_ok()
}

/// The text with one member or element per line.
pub fn lay_out(text: &str, limits: &Limits, stop: Stop) -> Result<String, LayoutError> {
    let laid_out = write(text, limits, stop)?;
    if !same_tokens(text, &laid_out) {
        return Err(LayoutError::Changed);
    }
    Ok(laid_out)
}

fn write(text: &str, limits: &Limits, stop: Stop) -> Result<String, LayoutError> {
    let mut tokens = Tokens::new(text);
    let mut pacer = Pacer::new(stop, limits.stop_check_bytes);
    let mut output = String::new();
    let mut previous = None;
    loop {
        if pacer.stopped_at(tokens.position) {
            return Err(LayoutError::Stopped);
        }
        let token = match tokens.next_token() {
            Ok(Some(token)) => token,
            Ok(None) => return Ok(output),
            Err(offset) => {
                return Err(LayoutError::NotWellFormed(Position::of(text, offset)));
            }
        };
        if tokens.depth() > limits.nesting_levels {
            return Err(LayoutError::TooDeep);
        }
        push_space(&mut output, previous, token.kind, tokens.depth(), limits);
        output.push_str(token.text);
        if output.len() > limits.output_bytes {
            return Err(LayoutError::TooLarge);
        }
        previous = Some(token.kind);
    }
}

/// `depth` is the one after the token: inside what it opens, outside what it closes.
fn push_space(
    output: &mut String,
    previous: Option<Kind>,
    next: Kind,
    depth: usize,
    limits: &Limits,
) {
    let opened = matches!(previous, Some(Kind::OpenObject | Kind::OpenArray));
    let closes = matches!(next, Kind::CloseObject | Kind::CloseArray);
    // @NOTE: `{}` and `[]` stay on one line.
    let empty = opened && closes;
    let breaks = !empty && (opened || closes || previous == Some(Kind::Comma));
    if breaks {
        output.push('\n');
        let opens = matches!(next, Kind::OpenObject | Kind::OpenArray);
        let level = depth.saturating_sub(usize::from(opens));
        let spaces = level.saturating_mul(limits.indent_spaces);
        output.extend(std::iter::repeat_n(' ', spaces));
    } else if previous == Some(Kind::Colon) {
        output.push(' ');
    }
}

fn same_tokens(before: &str, after: &str) -> bool {
    let mut left = Tokens::new(before);
    let mut right = Tokens::new(after);
    loop {
        match (left.next_token(), right.next_token()) {
            (Ok(None), Ok(None)) => return true,
            (Ok(Some(a)), Ok(Some(b))) if a.kind == b.kind && a.text == b.text => {}
            _ => return false,
        }
    }
}

/// The most containers open at once, also in a text that is not JSON: what a parser that
/// colors it would have to hold.
pub fn depth(text: &str) -> usize {
    let mut depth = 0usize;
    let mut deepest = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for byte in text.bytes() {
        if in_string {
            in_string = escaped || byte != b'"';
            escaped = !escaped && byte == b'\\';
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}
