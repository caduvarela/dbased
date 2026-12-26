//! The pieces of XML markup, each checked for its own shape.

/// Elements of HTML that have no end tag, so that they open no level.
const VOID_HTML: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr", "param",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Start,
    /// `<a/>`.
    Empty,
    End,
    Text,
    CData,
    Comment,
    Instruction,
    Doctype,
}

pub(super) struct Token<'a> {
    pub(super) kind: Kind,
    pub(super) text: &'a str,
    /// Of an element's tag; empty otherwise.
    pub(super) name: &'a str,
    /// What `xml:space` says on a start tag.
    pub(super) preserves_space: Option<bool>,
}

pub(super) fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

// @NOTE: any character beyond ASCII is let through; the exact name classes of XML would
// not change what is safe to lay out.
fn is_name_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte == b':' || byte >= 0x80
}

fn is_name(byte: u8) -> bool {
    is_name_start(byte) || byte.is_ascii_digit() || byte == b'-' || byte == b'.'
}

pub(super) struct Lexer<'a> {
    text: &'a str,
    position: usize,
}

impl<'a> Lexer<'a> {
    pub(super) fn new(text: &'a str) -> Self {
        // @NOTE: a byte order mark is how a document was stored, not a part of it.
        let position = if text.starts_with('\u{feff}') { 3 } else { 0 };
        Self { text, position }
    }

    pub(super) fn position(&self) -> usize {
        self.position
    }

    /// `Err` carries the byte where the markup goes wrong.
    pub(super) fn next_token(&mut self) -> Result<Option<Token<'a>>, usize> {
        let start = self.position;
        let rest = &self.text[start..];
        if rest.is_empty() {
            return Ok(None);
        }
        let mut name = "";
        let mut preserves_space = None;
        let kind = if !rest.starts_with('<') {
            self.text_run()?;
            Kind::Text
        } else if rest.starts_with("<!--") {
            self.past(4, "-->")?;
            Kind::Comment
        } else if rest.starts_with("<![CDATA[") {
            self.past(9, "]]>")?;
            Kind::CData
        } else if rest.starts_with("<?") {
            self.past(2, "?>")?;
            Kind::Instruction
        } else if rest.starts_with("<!DOCTYPE") {
            self.doctype()?;
            Kind::Doctype
        } else if rest.starts_with("</") {
            self.position += 2;
            name = self.name()?;
            self.spaces();
            self.expect(b'>')?;
            Kind::End
        } else {
            self.position += 1;
            name = self.name()?;
            self.attributes(&mut preserves_space)?
        };
        let text = &self.text[start..self.position];
        Ok(Some(Token {
            kind,
            text,
            name,
            preserves_space,
        }))
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.position).copied()
    }

    fn expect(&mut self, byte: u8) -> Result<(), usize> {
        if self.peek() != Some(byte) {
            return Err(self.position);
        }
        self.position += 1;
        Ok(())
    }

    fn spaces(&mut self) -> bool {
        let start = self.position;
        while self.peek().is_some_and(is_space) {
            self.position += 1;
        }
        self.position > start
    }

    fn past(&mut self, opening: usize, closing: &str) -> Result<(), usize> {
        let from = self.position + opening;
        let found = self.text[from..].find(closing).ok_or(self.position)?;
        self.position = from + found + closing.len();
        Ok(())
    }

    fn name(&mut self) -> Result<&'a str, usize> {
        let start = self.position;
        if !self.peek().is_some_and(is_name_start) {
            return Err(start);
        }
        while self.peek().is_some_and(is_name) {
            self.position += 1;
        }
        Ok(&self.text[start..self.position])
    }

    /// Checks that `&` opens a reference. It is never expanded.
    fn reference(&mut self) -> Result<(), usize> {
        let start = self.position;
        self.position += 1;
        if self.peek() == Some(b'#') {
            self.position += 1;
        }
        let body = self.position;
        while self.peek().is_some_and(is_name) {
            self.position += 1;
        }
        if self.position == body || self.peek() != Some(b';') {
            return Err(start);
        }
        self.position += 1;
        Ok(())
    }

    fn text_run(&mut self) -> Result<(), usize> {
        while let Some(byte) = self.peek() {
            match byte {
                b'<' => break,
                b'&' => self.reference()?,
                _ => self.position += 1,
            }
        }
        Ok(())
    }

    fn quoted(&mut self) -> Result<&'a str, usize> {
        let quote = match self.peek() {
            Some(quote @ (b'"' | b'\'')) => quote,
            _ => return Err(self.position),
        };
        self.position += 1;
        let start = self.position;
        while let Some(byte) = self.peek() {
            match byte {
                _ if byte == quote => {
                    self.position += 1;
                    return Ok(&self.text[start..self.position - 1]);
                }
                b'<' => break,
                b'&' => self.reference()?,
                _ => self.position += 1,
            }
        }
        Err(self.position)
    }

    /// The rest of a start tag, after its name.
    fn attributes(&mut self, preserves_space: &mut Option<bool>) -> Result<Kind, usize> {
        loop {
            let spaced = self.spaces();
            match self.peek() {
                Some(b'>') => {
                    self.position += 1;
                    return Ok(Kind::Start);
                }
                Some(b'/') => {
                    self.position += 1;
                    self.expect(b'>')?;
                    return Ok(Kind::Empty);
                }
                _ if !spaced => return Err(self.position),
                _ => {}
            }
            let name = self.name()?;
            self.spaces();
            self.expect(b'=')?;
            self.spaces();
            let value = self.quoted()?;
            if name == "xml:space" {
                *preserves_space = Some(value == "preserve");
            }
        }
    }

    /// Finds the end of a DOCTYPE, past its internal subset, without reading what it declares.
    fn doctype(&mut self) -> Result<(), usize> {
        let start = self.position;
        self.position += "<!DOCTYPE".len();
        let mut brackets = 0usize;
        while let Some(byte) = self.peek() {
            let rest = &self.text.as_bytes()[self.position..];
            match byte {
                b'"' => {
                    self.past(1, "\"")?;
                    continue;
                }
                b'\'' => {
                    self.past(1, "'")?;
                    continue;
                }
                b'<' if rest.starts_with(b"<!--") => {
                    self.past(4, "-->")?;
                    continue;
                }
                b'[' => brackets += 1,
                b']' => brackets = brackets.saturating_sub(1),
                b'>' if brackets == 0 => {
                    self.position += 1;
                    return Ok(());
                }
                _ => {}
            }
            self.position += 1;
        }
        Err(start)
    }
}

pub(super) fn depth(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut deepest = 0usize;
    for (at, byte) in bytes.iter().enumerate() {
        match (*byte, bytes.get(at + 1)) {
            (b'<', Some(b'/')) => depth = depth.saturating_sub(1),
            (b'<', Some(&next)) if is_name_start(next) && !is_void(&bytes[at + 1..]) => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            (b'/', Some(b'>')) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

fn is_void(tag: &[u8]) -> bool {
    VOID_HTML.iter().any(|name| {
        let head = tag.get(..name.len());
        let named = head.is_some_and(|head| head.eq_ignore_ascii_case(name.as_bytes()));
        named && !tag.get(name.len()).copied().is_some_and(is_name)
    })
}
