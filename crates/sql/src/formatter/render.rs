//! A small pretty printer: a group stays on one line when it fits, else its soft breaks become
//! line breaks.

use super::KeywordCase;
use super::atom::Atom;
use crate::indentation::Indentation;
use crate::token::TokenKind;

const MAX_WIDTH: usize = 100;
// @NOTE: only for where lines are broken; the editor says how wide a tab is drawn.
const TAB_WIDTH: usize = 4;
/// Where the content of a river clause starts, from the edge of its query.
pub(super) const RIVER: usize = 7;
// @NOTE: further right than this a river has too little room left.
const LAST_ALIGNED_COLUMN: usize = 50;
// @NOTE: how far in a block or a moved subquery starts.
const BLOCK_INDENT: usize = 4;

pub(super) enum Doc {
    Atom(usize),
    /// A line break when the group around it is broken, else nothing.
    Soft,
    Hard,
    Concat(Vec<Doc>),
    Indent(Box<Doc>),
    /// With its width on one line; `None` when it cannot be on one line.
    Group(Box<Doc>, Option<usize>),
    /// A clause of a river: its line breaks go where the content of the query starts.
    Clause(Box<Doc>),
    /// A line break this many columns left of where the content starts.
    Hang(usize),
    /// `Hang` when the group around it is broken, else nothing.
    SoftHang(usize),
    /// A line break to the edge of the query.
    BaseLine,
    /// Blanks ahead of a word that no line break precedes.
    Pad(usize),
    /// Content whose line breaks are aligned to a column.
    Align(Place, Box<Doc>),
}

/// Which column `Doc::Align` takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// Where the content starts, when the group around it is broken.
    Column,
    /// `Column`, or a new line when that is too far right.
    Bracket,
    /// `Bracket` for a subquery, which is a river of its own there.
    Query,
    /// A river on the lines after this one, indented from the edge of the query.
    Block,
}

pub(super) struct Printer<'a, 'b> {
    pub atoms: &'b [Atom<'a>],
    pub spaces: &'b [bool],
    /// Which atoms are read as keywords: only their case may change.
    pub keywords: &'b [bool],
    pub keyword_case: KeywordCase,
    pub line_ending: &'static str,
    pub indentation: Indentation,
}

#[derive(Default)]
struct Output {
    text: String,
    column: usize,
    indent: usize,
    /// The indent of a line break not yet written, so that several make one.
    pending_line: Option<usize>,
    /// The edge of the river being written.
    base: usize,
}

impl Printer<'_, '_> {
    pub fn group(&self, content: Doc) -> Doc {
        let width = self.width(&content, last_atom(&content));
        Doc::Group(Box::new(content), width)
    }

    fn width(&self, doc: &Doc, last: Option<usize>) -> Option<usize> {
        match doc {
            Doc::Atom(index) => {
                let atom = &self.atoms[*index];
                let broken_string = self.continues_string(*index);
                // @NOTE: a `/* */` that trails the group is followed by whatever breaks the line
                // after it. Counting that break would break the group on the second format.
                let trails_group = last == Some(*index)
                    && atom.kind == TokenKind::BlockComment
                    && !atom.newline_before;
                let ends_line = atom.ends_its_line() && !trails_group;
                if ends_line || atom.text.contains('\n') || broken_string {
                    return None;
                }
                Some(atom.text.chars().count() + usize::from(self.spaces[*index]))
            }
            Doc::Soft => Some(0),
            Doc::Hard => None,
            Doc::Concat(parts) => parts
                .iter()
                .try_fold(0, |total, part| Some(total + self.width(part, last)?)),
            Doc::Indent(content) => self.width(content, last),
            Doc::Group(_, width) => *width,
            // @NOTE: a river measures its own groups.
            Doc::Clause(_)
            | Doc::Hang(_)
            | Doc::SoftHang(_)
            | Doc::BaseLine
            | Doc::Pad(_)
            | Doc::Align(..) => None,
        }
    }

    /// The text, and whether it ends where only a new line may follow.
    pub fn print(&self, doc: &Doc) -> (String, bool) {
        let mut output = Output::default();
        self.write(doc, true, &mut output);
        let must_break = output.pending_line.is_some();
        (output.text, must_break)
    }

    fn write(&self, doc: &Doc, broken: bool, output: &mut Output) {
        match doc {
            Doc::Atom(index) => self.write_atom(*index, output),
            Doc::Soft if broken => output.pending_line = Some(output.indent),
            Doc::Soft => {}
            Doc::Hard => output.pending_line = Some(output.indent),
            Doc::Concat(parts) => {
                for part in parts {
                    self.write(part, broken, output);
                }
            }
            Doc::Indent(content) => {
                output.indent += self.indent_width();
                self.write(content, broken, output);
                output.indent -= self.indent_width();
            }
            Doc::Group(content, width) => {
                let start = output.pending_line.unwrap_or(output.column);
                let fits = width.is_some_and(|width| start + width < MAX_WIDTH);
                self.write(content, !fits, output);
            }
            Doc::Clause(content) => {
                let outer = output.indent;
                output.indent = output.base + RIVER;
                self.write(content, broken, output);
                output.indent = outer;
            }
            Doc::SoftHang(_) if !broken => {}
            Doc::Hang(columns) | Doc::SoftHang(columns) => {
                let column = output.indent.saturating_sub(*columns);
                output.pending_line = Some(column.max(output.base));
            }
            Doc::BaseLine => output.pending_line = Some(output.base),
            Doc::Pad(columns) => {
                if output.pending_line.is_none() {
                    output.text.extend(std::iter::repeat_n(' ', *columns));
                    output.column += columns;
                }
            }
            Doc::Align(place, content) => self.align(*place, content, broken, output),
        }
    }

    fn align(&self, place: Place, content: &Doc, broken: bool, output: &mut Output) {
        if !broken && matches!(place, Place::Column | Place::Bracket) {
            self.write(content, broken, output);
            return;
        }
        let (indent, base) = (output.indent, output.base);
        // @NOTE: only a `CASE` has a blank ahead of where it is aligned.
        let space =
            place == Place::Column && first_atom(content).is_some_and(|index| self.spaces[index]);
        let column = output
            .pending_line
            .unwrap_or(output.column + usize::from(space));
        let too_far = match place {
            Place::Column => false,
            Place::Bracket | Place::Query => column > LAST_ALIGNED_COLUMN,
            Place::Block => true,
        };
        output.indent = column;
        if too_far {
            // @NOTE: a subquery goes back toward its clause, brackets only one level in.
            let from = if place == Place::Bracket {
                indent
            } else {
                base
            };
            output.indent = from + BLOCK_INDENT;
            output.pending_line = Some(output.indent);
        }
        if matches!(place, Place::Query | Place::Block) {
            output.base = output.indent;
        }
        self.write(content, broken, output);
        output.indent = indent;
        output.base = base;
    }

    // @NOTE: Postgres joins string literals only across a line break.
    pub fn continues_string(&self, index: usize) -> bool {
        let is_string = |atom: &Atom| atom.kind == TokenKind::String;
        index > 0
            && is_string(&self.atoms[index])
            && self.atoms[index].newline_before
            && is_string(&self.atoms[index - 1])
    }

    fn indent_width(&self) -> usize {
        match self.indentation {
            Indentation::Spaces(width) => usize::from(width),
            Indentation::Tabs => TAB_WIDTH,
        }
    }

    fn write_indent(&self, columns: usize, output: &mut Output) {
        let (character, count) = match self.indentation {
            Indentation::Spaces(_) => (' ', columns),
            Indentation::Tabs => ('\t', columns / TAB_WIDTH),
        };
        output.text.extend(std::iter::repeat_n(character, count));
    }

    fn write_atom(&self, index: usize, output: &mut Output) {
        let atom = &self.atoms[index];
        let trails = atom.ends_its_line() && !atom.newline_before && !output.text.is_empty();
        if trails {
            // @NOTE: stays on the line it was written on, ahead of a break already asked for.
            if self.spaces[index] {
                output.text.push(' ');
            }
            output.text.push_str(atom.text);
            output.pending_line.get_or_insert(output.indent);
            return;
        }
        if atom.owns_its_line() {
            output.pending_line = Some(output.pending_line.unwrap_or(output.indent));
        }
        if self.continues_string(index) {
            output.pending_line = Some(output.pending_line.unwrap_or(output.indent));
        }
        self.separate(index, output);
        let start = output.text.len();
        self.write_text(index, &mut output.text);
        let written = &output.text[start..];
        output.column = match written.rfind('\n') {
            Some(newline) => written[newline + 1..].chars().count(),
            None => output.column + written.chars().count(),
        };
        if atom.ends_its_line() {
            output.pending_line = Some(output.indent);
        }
    }

    fn write_text(&self, index: usize, text: &mut String) {
        let typed = self.atoms[index].text;
        match self.keyword_case {
            KeywordCase::Upper if self.keywords[index] => {
                text.push_str(&typed.to_ascii_uppercase());
            }
            KeywordCase::Lower if self.keywords[index] => {
                text.push_str(&typed.to_ascii_lowercase());
            }
            _ => text.push_str(typed),
        }
    }

    fn separate(&self, index: usize, output: &mut Output) {
        if let Some(indent) = output.pending_line.take() {
            if !output.text.is_empty() {
                output.text.push_str(self.line_ending);
                self.write_indent(indent, output);
                output.column = indent;
            }
        } else if self.spaces[index] && !output.text.is_empty() {
            output.text.push(' ');
            output.column += 1;
        }
    }
}

/// The atom a document ends with, not counting line breaks.
fn last_atom(doc: &Doc) -> Option<usize> {
    match doc {
        Doc::Atom(index) => Some(*index),
        Doc::Concat(parts) => parts.iter().rev().find_map(last_atom),
        Doc::Group(content, _)
        | Doc::Indent(content)
        | Doc::Clause(content)
        | Doc::Align(_, content) => last_atom(content),
        _ => None,
    }
}

/// The first atom of what a river aligns.
fn first_atom(doc: &Doc) -> Option<usize> {
    match doc {
        Doc::Atom(index) => Some(*index),
        Doc::Concat(parts) => parts.iter().find_map(first_atom),
        Doc::Group(content, _)
        | Doc::Indent(content)
        | Doc::Clause(content)
        | Doc::Align(_, content) => first_atom(content),
        _ => None,
    }
}
