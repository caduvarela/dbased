//! How a text is indented: the unit a tab of the editor and the formatter use, and what a text
//! already written tells about it.

use crate::scanner::tokenize;
use crate::token::{Dialect, Token, TokenKind};

/// The widest indentation in spaces.
pub const MAX_INDENT: u8 = 8;

/// The steps between lines that count as evidence; anything else is taken for alignment.
const STEPS: [usize; 4] = [2, 3, 4, 8];
const MIN_EVIDENCE: usize = 2;
// @NOTE: the start of a text says enough, and a dump can be many megabytes.
const SCANNED_BYTES: usize = 64 * 1024;

/// One level of indentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indentation {
    Spaces(u8),
    /// One tab character.
    Tabs,
}

impl Default for Indentation {
    fn default() -> Self {
        Self::Spaces(4)
    }
}

/// The indentation `source` is written with, or `None` when it shows too little of one.
/// Lines that start inside a string or a block comment are not looked at.
pub fn detect_indentation(source: &str) -> Option<Indentation> {
    let text = scanned(source);
    // @NOTE: the dialects differ little in where a string or comment ends, and Postgres also
    // knows dollar quotes.
    let tokens = tokenize(text, Dialect::Postgres);
    let mut counts = Counts::default();
    let mut token = 0;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        while tokens.get(token).is_some_and(|next| next.span.end <= start) {
            token += 1;
        }
        if !continues(tokens.get(token), start) {
            counts.add(line);
        }
        start += line.len();
    }
    counts.verdict()
}

/// The first whole lines of `source`, up to the limit.
fn scanned(source: &str) -> &str {
    if source.len() <= SCANNED_BYTES {
        return source;
    }
    let end = source.as_bytes()[..SCANNED_BYTES]
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |newline| newline + 1);
    &source[..end]
}

/// Whether the line at `start` is the continuation of a token.
fn continues(token: Option<&Token>, start: usize) -> bool {
    // @NOTE: a dollar-quoted body is code, often all the code of a function's definition.
    token.is_some_and(|token| {
        !matches!(token.kind, TokenKind::Whitespace | TokenKind::DollarString)
            && token.span.start < start
    })
}

#[derive(Default)]
struct Counts {
    /// How often each of `STEPS` separates a line from the one before.
    steps: [usize; STEPS.len()],
    tab_lines: usize,
    space_lines: usize,
    /// The spaces before the last line, unless it was indented with tabs.
    previous: Option<usize>,
}

impl Counts {
    fn add(&mut self, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        if line.starts_with('\t') {
            self.tab_lines += 1;
            self.previous = None;
            return;
        }
        let spaces = line.len() - line.trim_start_matches(' ').len();
        self.space_lines += usize::from(spaces > 0);
        if let Some(previous) = self.previous {
            let difference = spaces.abs_diff(previous);
            if let Some(step) = STEPS.iter().position(|&step| step == difference) {
                self.steps[step] += 1;
            }
        }
        self.previous = Some(spaces);
    }

    fn verdict(&self) -> Option<Indentation> {
        if self.tab_lines >= MIN_EVIDENCE && self.tab_lines > self.space_lines {
            return Some(Indentation::Tabs);
        }
        let most = self.steps.iter().copied().max()?;
        if most < MIN_EVIDENCE {
            return None;
        }
        // @NOTE: on a tie the smaller step, as the larger one is often two levels of it.
        let step = self.steps.iter().position(|&count| count == most)?;
        u8::try_from(STEPS[step]).ok().map(Indentation::Spaces)
    }
}
