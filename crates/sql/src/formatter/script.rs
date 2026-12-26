//! Walks a script statement by statement, keeping what lies between them.

use super::atom::{Atom, atoms};
use super::casing::keywords;
use super::layout::Layout;
use super::render::{Doc, Printer};
use super::spacing::spaces;
use super::tree::{self, Node};
use crate::scanner::tokenize;
use crate::split::split_statements;
use crate::token::{Dialect, TokenKind};

/// Statements whose words after the first are not clauses.
const UNSPLIT_HEADS: [&str; 17] = [
    "alter",
    "begin",
    "call",
    "commit",
    "drop",
    "grant",
    "pragma",
    "release",
    "revoke",
    "rollback",
    "savepoint",
    "set",
    "show",
    "start",
    "truncate",
    "use",
    "vacuum",
];
const VERBATIM_HEADS: [&str; 4] = ["copy", "declare", "delimiter", "do"];
const ROUTINE_KINDS: [&str; 4] = ["event", "function", "procedure", "trigger"];

struct Writer<'a> {
    source: &'a str,
    dialect: Dialect,
    line_ending: &'static str,
    output: String,
    /// Where the source was last consumed.
    consumed: usize,
    /// The next thing written starts a statement that follows another one.
    after_statement: bool,
    custom_delimiter: bool,
    /// The last thing written in a gap is a `--` comment, which would swallow what follows.
    line_is_commented: bool,
}

pub(super) fn format_script(source: &str, dialect: Dialect, line_ending: &'static str) -> String {
    let mut writer = Writer {
        source,
        dialect,
        line_ending,
        output: String::with_capacity(source.len() + source.len() / 4),
        consumed: 0,
        after_statement: false,
        custom_delimiter: false,
        line_is_commented: false,
    };
    for statement in split_statements(source, dialect) {
        let first = tokenize(statement.text(source), dialect)
            .into_iter()
            .find(|token| !token.kind.is_trivia());
        let start = statement.span.start + first.map_or(0, |token| token.span.start);
        writer.gap(start);
        let end = statement.span.end;
        let terminator = statement.terminator;
        let custom =
            writer.custom_delimiter || terminator.is_some_and(|span| span.text(source) != ";");
        let written = writer.statement(start, end, custom);
        writer.consumed = end;
        writer.line_is_commented = false;
        if let Some(span) = terminator {
            if written.ends_in_comment {
                writer.output.push_str(line_ending);
            } else if written.verbatim {
                // @NOTE: what was not understood may depend on the space before its terminator.
                writer.output.push_str(&source[end..span.start]);
            }
            writer.output.push_str(span.text(source));
            writer.consumed = span.end;
        }
        writer.after_statement = true;
        if is_copy_from_input(statement.text(source), dialect) {
            writer.output.push_str(&source[writer.consumed..]);
            return writer.output;
        }
    }
    writer.gap(source.len());
    writer.output
}

fn is_copy_from_input(statement: &str, dialect: Dialect) -> bool {
    let atoms = atoms(statement, dialect);
    let copy = atoms
        .iter()
        .find(|atom| !atom.is_comment())
        .is_some_and(|atom| atom.is("copy"));
    copy && atoms.iter().any(|atom| atom.is("stdin"))
}

impl Writer<'_> {
    /// Writes what lies before `end`: comments, stray terminators and `DELIMITER` lines.
    fn gap(&mut self, end: usize) {
        let gap = &self.source[self.consumed..end.max(self.consumed)];
        self.consumed = end;
        let atoms = atoms(gap, self.dialect);
        let directive = atoms
            .iter()
            .any(|atom| !atom.is_comment() && atom.text != ";");
        if directive || self.custom_delimiter {
            self.verbatim_gap(gap);
            return;
        }
        let mut newlines = leading_newlines(gap);
        let mut remaining = gap;
        for atom in &atoms {
            let at = remaining.find(atom.text).unwrap_or(0);
            newlines = remaining[..at].matches('\n').count();
            remaining = &remaining[at + atom.text.len()..];
            self.gap_atom(atom, newlines);
            newlines = 0;
        }
        if end < self.source.len() {
            let trailing = if atoms.is_empty() {
                newlines
            } else {
                remaining.matches('\n').count()
            };
            self.before_statement(atoms.last(), trailing);
        }
    }

    fn gap_atom(&mut self, atom: &Atom, newlines: usize) {
        if atom.text == ";" {
            if std::mem::take(&mut self.line_is_commented) {
                self.break_line(false);
            }
            self.output.push(';');
            return;
        }
        self.line_is_commented = atom.kind == TokenKind::LineComment;
        if newlines > 0 && !self.output.is_empty() {
            self.break_line(newlines > 1 || self.after_statement);
            self.after_statement = false;
        } else if !self.output.is_empty() {
            self.output.push(' ');
        }
        self.output.push_str(atom.text);
    }

    fn before_statement(&mut self, last: Option<&Atom>, newlines: usize) {
        if self.output.is_empty() {
            return;
        }
        let comment = last.filter(|atom| atom.is_comment());
        match comment {
            Some(atom) if newlines == 0 && atom.kind != TokenKind::LineComment => {
                self.output.push(' ');
            }
            Some(_) => self.break_line(newlines > 1 || self.after_statement),
            None => self.break_line(true),
        }
        self.after_statement = false;
    }

    fn break_line(&mut self, blank: bool) {
        self.output.push_str(self.line_ending);
        if blank {
            self.output.push_str(self.line_ending);
        }
    }

    fn verbatim_gap(&mut self, gap: &str) {
        for line in gap.lines() {
            let mut words = line.split_whitespace();
            if words
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case("delimiter"))
            {
                self.custom_delimiter = words.next().is_some_and(|word| word != ";");
            }
        }
        self.output.push_str(gap);
        self.after_statement = false;
    }

    fn statement(&mut self, start: usize, end: usize, custom_delimiter: bool) -> Written {
        let text = &self.source[start..end];
        let formatted = (!custom_delimiter)
            .then(|| format_statement(text, self.dialect, self.line_ending))
            .flatten();
        match formatted {
            Some((formatted, ends_in_comment)) => {
                self.output.push_str(&formatted);
                Written {
                    ends_in_comment,
                    verbatim: false,
                }
            }
            None => {
                self.output.push_str(text);
                let last = atoms(text, self.dialect).pop();
                Written {
                    ends_in_comment: last.is_some_and(|atom| atom.kind == TokenKind::LineComment),
                    verbatim: true,
                }
            }
        }
    }
}

struct Written {
    /// The terminator must go on a new line.
    ends_in_comment: bool,
    verbatim: bool,
}

fn leading_newlines(gap: &str) -> usize {
    let blank = gap.len() - gap.trim_start().len();
    gap[..blank].matches('\n').count()
}

/// `None` for a statement that is not understood and must stay as it is.
fn format_statement(
    text: &str,
    dialect: Dialect,
    line_ending: &'static str,
) -> Option<(String, bool)> {
    let atoms = atoms(text, dialect);
    let head = atoms
        .iter()
        .find(|atom| !atom.is_comment() && atom.text != "(")?;
    let unknown = atoms.iter().any(|atom| atom.kind == TokenKind::Unknown);
    if unknown || head.is_any(&VERBATIM_HEADS) || is_unterminated(&atoms, dialect) {
        return None;
    }
    let routine = head.is("create")
        && atoms
            .iter()
            .take(16)
            .any(|atom| atom.is_any(&ROUTINE_KINDS));
    if routine {
        return None;
    }
    let nodes = tree::build(&atoms)?;
    let spaces = spaces(&atoms);
    let upper = keywords(&atoms, dialect);
    let layout = Layout {
        printer: Printer {
            atoms: &atoms,
            spaces: &spaces,
            upper: &upper,
            line_ending,
        },
    };
    let doc = if head.is_any(&UNSPLIT_HEADS) {
        layout.sequence(&nodes)
    } else if head.is("create") {
        create(&layout, &atoms, &nodes)
    } else {
        layout.query(&nodes)
    };
    Some(layout.printer.print(&doc))
}

fn create(layout: &Layout, atoms: &[Atom], nodes: &[Node]) -> Doc {
    let definitions = nodes
        .iter()
        .position(|node| matches!(node, Node::Group { .. }));
    let Some(position) = definitions else {
        return layout.query(nodes);
    };
    let is_table = nodes[..position]
        .iter()
        .any(|node| matches!(node, Node::Leaf(index) if atoms[*index].is("table")));
    let Node::Group { open, body, close } = &nodes[position] else {
        return layout.query(nodes);
    };
    if !is_table {
        return layout.query(nodes);
    }
    Doc::Concat(vec![
        layout.sequence(&nodes[..position]),
        layout.definitions(*open, body, *close),
        layout.sequence(&nodes[position + 1..]),
    ])
}

/// A string, quoted name or comment left open runs to the end of the text.
fn is_unterminated(atoms: &[Atom], dialect: Dialect) -> bool {
    let Some(last) = atoms.last() else {
        return false;
    };
    if last.kind == TokenKind::LineComment {
        return false;
    }
    let probe = format!("{} x", last.text);
    tokenize(&probe, dialect)
        .first()
        .is_some_and(|token| token.span.end > last.text.len())
}
