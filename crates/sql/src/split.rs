use crate::blank_line::{StatementShape, is_blank_line};
use crate::block::BlockTracker;
use crate::scanner::Scanner;
use crate::token::{Dialect, Span, Token, TokenKind};

/// One statement of a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Statement {
    /// Trimmed range without the terminator; leading and inner comments are kept.
    pub span: Span,
    /// The `;` (or custom delimiter) that ended it; `None` for a trailing statement and for one
    /// ended by a blank line.
    pub terminator: Option<Span>,
}

impl Statement {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        self.span.text(source)
    }
}

/// Splits a script on top-level terminators, and on a blank line that clearly separates two
/// statements (docs/PROJECT.md 9.4.1), skipping statements that hold only whitespace or comments. Works on half-typed SQL: an unterminated string swallows the rest.
pub fn split_statements(source: &str, dialect: Dialect) -> Vec<Statement> {
    Splitter::new(source, dialect).collect()
}

/// What `statement_at` answers over `split_statements`, reading only from `start` to the end of
/// that statement. `start` is where a statement of the script begins, or 0: a `DELIMITER`
/// above it is not seen.
pub fn statement_from(
    source: &str,
    start: usize,
    cursor: usize,
    dialect: Dialect,
) -> Option<Statement> {
    let mut splitter = Splitter::new(source, dialect);
    splitter.scanner.skip_to(start);
    let mut found = None;
    for statement in splitter {
        if statement.span.start > cursor {
            return found.or(Some(statement));
        }
        if cursor <= statement.span.end {
            return Some(statement);
        }
        found = Some(statement);
    }
    found
}

/// Yields the statements of a script one at a time, scanning no further than it has to.
struct Splitter<'a> {
    source: &'a str,
    dialect: Dialect,
    scanner: Scanner<'a>,
    current: Current,
    /// A token read but not yet placed, because a blank line ended the statement before it.
    held: Option<Token>,
}

impl<'a> Splitter<'a> {
    fn new(source: &'a str, dialect: Dialect) -> Self {
        Self {
            source,
            dialect,
            scanner: Scanner::new(source, dialect),
            current: Current::new(dialect),
            held: None,
        }
    }

    /// The statement the blank line above `token` ends, when it separates the two.
    fn end_at_blank_line(&mut self, token: &Token) -> Option<Statement> {
        // @NOTE: a custom delimiter says exactly where statements end.
        if token.kind.is_trivia() || self.scanner.has_custom_delimiter() {
            return None;
        }
        let blank = self.current.blank_line.take()?;
        if !self.current.may_end_before(token, self.source) {
            return None;
        }
        let next = Current::starting_at(self.dialect, blank.next_start);
        // @NOTE: a line comment keeps the `\r` of a CRLF break.
        let end = self.source[..blank.end].trim_end_matches('\r').len();
        std::mem::replace(&mut self.current, next).finish_at(end)
    }

    /// The statement `token` ends, if it is a terminator; else it joins the current one.
    fn place(&mut self, token: Token) -> Option<Statement> {
        let source = self.source;
        let directive = (self.dialect == Dialect::MySql && self.current.is_blank())
            .then(|| delimiter_directive(source, &token))
            .flatten();
        if let Some(directive) = directive {
            self.current = Current::new(self.dialect);
            self.scanner.skip_to(directive.line_end);
            self.scanner.set_delimiter(directive.delimiter);
            return None;
        }
        let ends_statement = match token.kind {
            TokenKind::Delimiter => true,
            TokenKind::Punctuation => {
                token.text(source) == ";"
                    && !self.scanner.has_custom_delimiter()
                    && !self.current.tracker.in_block()
            }
            _ => false,
        };
        if !ends_statement {
            self.current.push(&token, source);
            return None;
        }
        std::mem::replace(&mut self.current, Current::new(self.dialect)).finish(Some(token.span))
    }
}

impl Iterator for Splitter<'_> {
    type Item = Statement;

    fn next(&mut self) -> Option<Statement> {
        while let Some(token) = self.held.take().or_else(|| self.scanner.next()) {
            if token.kind == TokenKind::Whitespace {
                if is_blank_line(&token, self.source) {
                    self.current.note_blank_line();
                }
                continue;
            }
            if let Some(statement) = self.end_at_blank_line(&token) {
                self.held = Some(token);
                return Some(statement);
            }
            if let Some(statement) = self.place(token) {
                return Some(statement);
            }
        }
        std::mem::replace(&mut self.current, Current::new(self.dialect)).finish(None)
    }
}

/// The statement a cursor belongs to: the last one that starts at or before the cursor (so a
/// cursor inside it, on its terminator or in the gap after it all pick it), else the first one
/// after the cursor. `None` only when there are no statements.
pub fn statement_at(statements: &[Statement], cursor: usize) -> Option<&Statement> {
    let starting_before = statements
        .iter()
        .rev()
        .find(|statement| statement.span.start <= cursor);
    starting_before.or_else(|| statements.first())
}

struct Current {
    start: Option<usize>,
    end: usize,
    significant: bool,
    tracker: BlockTracker,
    shape: StatementShape,
    /// The first blank line since the last significant token.
    blank_line: Option<BlankLine>,
}

#[derive(Clone, Copy)]
struct BlankLine {
    /// Where the statement above ends if the blank line separates.
    end: usize,
    /// The first comment below it, which then belongs to the statement below.
    next_start: Option<usize>,
}

impl Current {
    fn new(dialect: Dialect) -> Self {
        Self {
            start: None,
            end: 0,
            significant: false,
            tracker: BlockTracker::new(dialect),
            shape: StatementShape::new(dialect),
            blank_line: None,
        }
    }

    fn starting_at(dialect: Dialect, start: Option<usize>) -> Self {
        Self {
            start,
            ..Self::new(dialect)
        }
    }

    fn note_blank_line(&mut self) {
        if self.significant {
            self.blank_line.get_or_insert(BlankLine {
                end: self.end,
                next_start: None,
            });
        }
    }

    fn may_end_before(&self, next: &Token, source: &str) -> bool {
        !self.tracker.in_block() && self.shape.may_end_before(next, source)
    }

    fn is_blank(&self) -> bool {
        !self.significant
    }

    fn push(&mut self, token: &Token, source: &str) {
        self.start.get_or_insert(token.span.start);
        self.end = token.span.end;
        self.shape.feed(token, source);
        if let Some(blank) = &mut self.blank_line {
            blank.next_start.get_or_insert(token.span.start);
        }
        if !token.kind.is_trivia() {
            self.significant = true;
            self.tracker.feed(token, source);
        }
    }

    fn finish_at(mut self, end: usize) -> Option<Statement> {
        self.end = end;
        self.finish(None)
    }

    fn finish(self, terminator: Option<Span>) -> Option<Statement> {
        let start = self.start?;
        if !self.significant {
            return None;
        }
        Some(Statement {
            span: Span {
                start,
                end: self.end,
            },
            terminator,
        })
    }
}

struct DelimiterDirective {
    /// `None` means back to the default `;`.
    delimiter: Option<String>,
    line_end: usize,
}

// @NOTE: `DELIMITER` is a client-side command of the mysql client; it is honored only at the
// start of a line and is never part of a statement sent to the server.
fn delimiter_directive(source: &str, token: &Token) -> Option<DelimiterDirective> {
    if token.kind != TokenKind::Word || !token.text(source).eq_ignore_ascii_case("DELIMITER") {
        return None;
    }
    let line_start = source[..token.span.start].rfind('\n').map_or(0, |i| i + 1);
    if !source[line_start..token.span.start].trim().is_empty() {
        return None;
    }
    let line_end = source[token.span.end..]
        .find('\n')
        .map_or(source.len(), |i| token.span.end + i);
    let argument = source[token.span.end..line_end].split_whitespace().next()?;
    let delimiter = (argument != ";").then(|| argument.to_string());
    Some(DelimiterDirective {
        delimiter,
        line_end,
    })
}
