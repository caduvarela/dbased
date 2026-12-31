//! A small pretty printer: a group stays on one line when it fits, else its soft breaks become
//! line breaks.

use super::KeywordCase;
use super::atom::Atom;
use crate::indentation::Indentation;
use crate::token::TokenKind;

const MAX_WIDTH: usize = 100;
// @NOTE: only for where lines are broken; the editor says how wide a tab is drawn.
const TAB_WIDTH: usize = 4;

pub(super) enum Doc {
    Atom(usize),
    /// A line break when the group around it is broken, else nothing.
    Soft,
    Hard,
    Concat(Vec<Doc>),
    Indent(Box<Doc>),
    /// With its width on one line; `None` when it cannot be on one line.
    Group(Box<Doc>, Option<usize>),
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
}

impl Printer<'_, '_> {
    pub fn group(&self, content: Doc) -> Doc {
        let width = self.width(&content);
        Doc::Group(Box::new(content), width)
    }

    fn width(&self, doc: &Doc) -> Option<usize> {
        match doc {
            Doc::Atom(index) => {
                let atom = &self.atoms[*index];
                let broken_string = self.continues_string(*index);
                if atom.ends_its_line() || atom.text.contains('\n') || broken_string {
                    return None;
                }
                Some(atom.text.chars().count() + usize::from(self.spaces[*index]))
            }
            Doc::Soft => Some(0),
            Doc::Hard => None,
            Doc::Concat(parts) => parts
                .iter()
                .try_fold(0, |total, part| Some(total + self.width(part)?)),
            Doc::Indent(content) => self.width(content),
            Doc::Group(_, width) => *width,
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
        }
    }

    // @NOTE: Postgres joins string literals only across a line break.
    fn continues_string(&self, index: usize) -> bool {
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
