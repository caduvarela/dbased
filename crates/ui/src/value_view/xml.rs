//! XML read as markup only: entities are never expanded and nothing is fetched. A line break
//! is added only where an element has no text of its own.

use super::{LayoutError, Limits, Pacer, Position, Stop};

mod lexer;

use lexer::{Kind, Lexer, Token, is_space};

/// What one reading of the whole document tells: whether each element, in the order they
/// open, may have its content laid out.
struct Document {
    lays_out: Vec<bool>,
    deepest: usize,
}

struct OpenElement<'a> {
    name: &'a str,
    index: usize,
    has_child: bool,
    has_text: bool,
    preserves_space: bool,
}

#[derive(Default)]
struct Reader<'a> {
    open: Vec<OpenElement<'a>>,
    lays_out: Vec<bool>,
    deepest: usize,
    roots: usize,
}

impl<'a> Reader<'a> {
    /// `false` when the token cannot be where it is.
    fn take(&mut self, token: &Token<'a>) -> bool {
        match token.kind {
            Kind::Start => self.start(token),
            Kind::Empty => {
                self.element();
            }
            Kind::End => return self.end(token),
            Kind::Text | Kind::CData => return self.content(token),
            Kind::Comment | Kind::Instruction => self.child(),
            Kind::Doctype => return self.open.is_empty() && self.roots == 0,
        }
        self.roots <= 1
    }

    fn child(&mut self) {
        if let Some(parent) = self.open.last_mut() {
            parent.has_child = true;
        }
    }

    fn element(&mut self) -> usize {
        if self.open.is_empty() {
            self.roots += 1;
        }
        self.child();
        self.lays_out.push(false);
        self.deepest = self.deepest.max(self.open.len() + 1);
        self.lays_out.len() - 1
    }

    fn start(&mut self, token: &Token<'a>) {
        let inherited = self.open.last().is_some_and(|open| open.preserves_space);
        let preserves_space = token.preserves_space.unwrap_or(inherited);
        let index = self.element();
        self.open.push(OpenElement {
            name: token.name,
            index,
            has_child: false,
            has_text: false,
            preserves_space,
        });
    }

    fn end(&mut self, token: &Token<'a>) -> bool {
        let Some(element) = self.open.pop() else {
            return false;
        };
        let lays_out = element.has_child && !element.has_text && !element.preserves_space;
        self.lays_out[element.index] = lays_out;
        element.name == token.name
    }

    fn content(&mut self, token: &Token<'a>) -> bool {
        let blank = token.kind == Kind::Text && token.text.bytes().all(is_space);
        match self.open.last_mut() {
            Some(element) => {
                element.has_text |= !blank;
                true
            }
            None => blank,
        }
    }
}

impl Document {
    fn read(text: &str, limits: &Limits, stop: Stop) -> Result<Self, LayoutError> {
        let mut lexer = Lexer::new(text);
        let mut pacer = Pacer::new(stop, limits.stop_check_bytes);
        let mut reader = Reader::default();
        let fail = |offset| LayoutError::NotWellFormed(Position::of(text, offset));
        loop {
            let start = lexer.position();
            if pacer.stopped_at(start) {
                return Err(LayoutError::Stopped);
            }
            let Some(token) = lexer.next_token().map_err(fail)? else {
                break;
            };
            if !reader.take(&token) {
                return Err(fail(start));
            }
        }
        if reader.roots != 1 || !reader.open.is_empty() {
            return Err(fail(text.len()));
        }
        Ok(Self {
            lays_out: reader.lays_out,
            deepest: reader.deepest,
        })
    }
}

/// Follows the elements of a document already read, saying how each token is placed.
struct Walk<'d> {
    document: &'d Document,
    next_element: usize,
    /// Whether the content of each open element is laid out. Once it is not, nothing
    /// inside it is.
    open: Vec<bool>,
}

impl<'d> Walk<'d> {
    fn new(document: &'d Document) -> Self {
        Self {
            document,
            next_element: 0,
            open: Vec::new(),
        }
    }

    fn depth(&self) -> usize {
        self.open.len()
    }

    /// Whether the content around the current place is laid out; the top level always is.
    fn here(&self) -> bool {
        self.open.last().copied().unwrap_or(true)
    }

    /// Whether this token is mere spacing that layout may replace.
    fn is_spacing(&self, token: &Token) -> bool {
        token.kind == Kind::Text && self.here() && token.text.bytes().all(is_space)
    }

    fn enter(&mut self) {
        let lays_out = self.document.lays_out.get(self.next_element);
        let lays_out = self.here() && lays_out.copied().unwrap_or(false);
        self.next_element += 1;
        self.open.push(lays_out);
    }

    fn pass(&mut self, kind: Kind) {
        match kind {
            Kind::Start => self.enter(),
            Kind::Empty => self.next_element += 1,
            Kind::End => {
                self.open.pop();
            }
            _ => {}
        }
    }
}

/// Whether the text is one well formed document.
pub fn check(text: &str, limits: &Limits, stop: Stop) -> Result<(), LayoutError> {
    Document::read(text, limits, stop).map(|_| ())
}

/// The document with one element per line, where that adds no text to any element.
pub fn lay_out(text: &str, limits: &Limits, stop: Stop) -> Result<String, LayoutError> {
    let document = Document::read(text, limits, stop)?;
    if document.deepest > limits.nesting_levels {
        return Err(LayoutError::TooDeep);
    }
    let mut laid_out = write(text, &document, limits, stop)?;
    // @NOTE: the lexer passes over a byte order mark, but layout must not lose it.
    if text.starts_with('\u{feff}') {
        laid_out.insert(0, '\u{feff}');
    }
    let after = Document::read(&laid_out, limits, stop)?;
    if !same_tokens(text, &document, &laid_out, &after) {
        return Err(LayoutError::Changed);
    }
    Ok(laid_out)
}

fn write(
    text: &str,
    document: &Document,
    limits: &Limits,
    stop: Stop,
) -> Result<String, LayoutError> {
    let mut lexer = Lexer::new(text);
    let mut pacer = Pacer::new(stop, limits.stop_check_bytes);
    let mut walk = Walk::new(document);
    let mut output = String::new();
    while let Ok(Some(token)) = lexer.next_token() {
        if pacer.stopped_at(lexer.position()) {
            return Err(LayoutError::Stopped);
        }
        if walk.is_spacing(&token) {
            continue;
        }
        if walk.here() && !output.is_empty() {
            let closes = token.kind == Kind::End;
            let depth = walk.depth().saturating_sub(usize::from(closes));
            output.push('\n');
            let spaces = depth.saturating_mul(limits.indent_spaces);
            output.extend(std::iter::repeat_n(' ', spaces));
        }
        walk.pass(token.kind);
        output.push_str(token.text);
        if output.len() > limits.output_bytes {
            return Err(LayoutError::TooLarge);
        }
    }
    Ok(output)
}

/// The next token that is not spacing.
fn next_significant<'a>(lexer: &mut Lexer<'a>, walk: &mut Walk) -> Option<Token<'a>> {
    while let Ok(Some(token)) = lexer.next_token() {
        if walk.is_spacing(&token) {
            continue;
        }
        walk.pass(token.kind);
        return Some(token);
    }
    None
}

fn same_tokens(before: &str, first: &Document, after: &str, second: &Document) -> bool {
    let (mut left, mut left_walk) = (Lexer::new(before), Walk::new(first));
    let (mut right, mut right_walk) = (Lexer::new(after), Walk::new(second));
    loop {
        let a = next_significant(&mut left, &mut left_walk);
        let b = next_significant(&mut right, &mut right_walk);
        match (a, b) {
            (None, None) => return true,
            (Some(a), Some(b)) if a.kind == b.kind && a.text == b.text => {}
            _ => return false,
        }
    }
}

/// The most elements open at once, also in markup that is not well formed, HTML included:
/// what a parser that colors it would have to hold.
pub fn depth(text: &str) -> usize {
    lexer::depth(text)
}
