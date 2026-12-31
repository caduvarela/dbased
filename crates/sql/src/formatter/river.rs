//! The river style (docs/PROJECT.md 33.6): the first word of every clause ends at column 6 and
//! what follows starts at column 8, in the query and again in every subquery.

use super::atom::Atom;
use super::clause::ClauseKind;
use super::layout::{Clause, Layout};
use super::render::{Doc, Place, RIVER};
use super::tree::Node;
use crate::token::TokenKind;

const FIRST_WORD_WIDTH: usize = RIVER - 1;
const JOIN_CONDITION: &str = "on";

pub(super) fn layout(layout: &Layout, nodes: &[Node]) -> Doc {
    River { layout }.query(nodes, 0)
}

struct River<'l, 'a, 'b> {
    layout: &'l Layout<'a, 'b>,
}

/// `tail` is how many columns follow on the line of what is laid out, so that a group breaks
/// when they would not fit beside it.
impl<'a> River<'_, 'a, '_> {
    fn atom(&self, node: &Node) -> Option<&Atom<'a>> {
        self.layout.atom(node)
    }

    fn query(&self, nodes: &[Node], tail: usize) -> Doc {
        let clauses = self.layout.clauses(nodes);
        let count = clauses.len();
        let parts = clauses
            .iter()
            .enumerate()
            .map(|(index, clause)| {
                let tail = if index + 1 == count { tail } else { 0 };
                self.clause(clause, index == 0, tail)
            })
            .collect();
        Doc::Concat(parts)
    }

    fn clause(&self, clause: &Clause, first: bool, tail: usize) -> Doc {
        let mut parts: Vec<Doc> = clause
            .comments
            .iter()
            .map(|node| self.node(node, 0))
            .collect();
        let word = self.first_word(clause.header);
        // @NOTE: nothing breaks ahead of the first clause, which is padded in place instead.
        if let Some(word) = word {
            let length = word.text.chars().count();
            if first && clause.comments.is_empty() {
                let pad = FIRST_WORD_WIDTH.saturating_sub(length);
                parts.push(Doc::Pad(if word.is("with") { 0 } else { pad }));
            } else {
                parts.push(self.break_before(word));
            }
        }
        // @NOTE: a break follows a comment that opens a line before the next keyword, which
        // makes it that clause's own. Writing it so at once gives a second pass nothing to move.
        let (content, comments) = clause.content.split_at(self.code_end(clause.content));
        let clause = Clause { content, ..*clause };
        parts.push(self.clause_body(&clause, word, tail));
        if !comments.is_empty() {
            parts.push(Doc::Hard);
            parts.extend(comments.iter().map(|node| self.node(node, 0)));
        }
        Doc::Clause(Box::new(Doc::Concat(parts)))
    }

    /// Where the comments that open a line at the end of `nodes` start.
    fn code_end(&self, nodes: &[Node]) -> usize {
        let comments = nodes
            .iter()
            .rev()
            .take_while(|node| self.atom(node).is_some_and(Atom::is_comment))
            .count();
        let start = nodes.len() - comments;
        let opens_line = |node: &Node| self.atom(node).is_some_and(|atom| atom.newline_before);
        nodes[start..]
            .iter()
            .position(opens_line)
            .map_or(nodes.len(), |at| start + at)
    }

    fn first_word(&self, nodes: &[Node]) -> Option<&Atom<'a>> {
        let atoms = self.layout.printer.atoms;
        nodes
            .iter()
            .filter_map(|node| match node {
                Node::Leaf(index) => Some(&atoms[*index]),
                _ => None,
            })
            .find(|atom| !atom.is_comment())
    }

    /// A line break after which `word` ends at the river.
    fn break_before(&self, word: &Atom) -> Doc {
        if word.is("with") {
            return Doc::BaseLine;
        }
        Doc::Hang(hang_of(word))
    }

    fn clause_body(&self, clause: &Clause, word: Option<&Atom>, tail: usize) -> Doc {
        // @NOTE: only a fragment starts without a keyword, and it reads as a condition.
        let Some(word) = word else {
            return self.terms(clause.content, tail);
        };
        if word.is("with") {
            return self.common_tables(clause, tail);
        }
        match clause.kind {
            Some(ClauseKind::List) => self.list(clause.header, clause.content, tail),
            Some(ClauseKind::Condition) if !word.is_any(&["where", "having"]) => {
                self.join(clause.header, clause.content, tail)
            }
            Some(ClauseKind::Condition) => Doc::Concat(vec![
                self.sequence(clause.header, 0),
                self.terms(clause.content, tail),
            ]),
            _ if word.is_any(&["union", "intersect", "except"])
                && self.holds_code(clause.content) =>
            {
                Doc::Concat(vec![
                    self.sequence(clause.header, 0),
                    Doc::BaseLine,
                    self.sequence(clause.content, tail),
                ])
            }
            _ => Doc::Concat(vec![
                self.sequence(clause.header, self.width_or_zero(clause.content, tail)),
                self.sequence(clause.content, tail),
            ]),
        }
    }

    /// Whether `nodes` hold anything but comments.
    fn holds_code(&self, nodes: &[Node]) -> bool {
        nodes
            .iter()
            .any(|node| !self.atom(node).is_some_and(Atom::is_comment))
    }

    /// On one line when it fits, else one item a line at the column of the content.
    fn list(&self, header: &[Node], content: &[Node], tail: usize) -> Doc {
        let items = self.layout.items(content);
        let mut parts = vec![self.sequence(header, 0)];
        if items.len() < 2 {
            parts.push(self.sequence(content, tail));
            return Doc::Concat(parts);
        }
        parts.extend(self.separated(items, tail));
        let width = self.joined_width(header, content, tail);
        Doc::Group(Box::new(Doc::Concat(parts)), width)
    }

    fn separated(&self, items: Vec<&[Node]>, tail: usize) -> Vec<Doc> {
        let count = items.len();
        let mut parts = Vec::new();
        for (index, item) in items.into_iter().enumerate() {
            if index > 0 {
                parts.push(Doc::Soft);
            }
            let tail = if index + 1 == count { tail } else { 0 };
            parts.push(self.sequence(item, tail));
        }
        parts
    }

    /// Each body of a `WITH` list is a block of its own, and each further name is at the edge.
    fn common_tables(&self, clause: &Clause, tail: usize) -> Doc {
        let mut parts = vec![self.sequence(clause.header, 0)];
        for (index, item) in self.layout.items(clause.content).into_iter().enumerate() {
            if index > 0 {
                parts.push(Doc::BaseLine);
            }
            for node in item {
                parts.push(match node {
                    Node::Group { open, body, close } if self.layout.is_query(body) => {
                        Doc::Concat(vec![
                            Doc::Atom(*open),
                            Doc::Align(Place::Block, Box::new(self.query(body, 0))),
                            Doc::BaseLine,
                            Doc::Atom(*close),
                        ])
                    }
                    _ => self.node(node, tail),
                });
            }
        }
        Doc::Concat(parts)
    }

    /// `ON` stays beside its join with one condition that fits, else it is in the river.
    fn join(&self, header: &[Node], content: &[Node], tail: usize) -> Doc {
        let on = content
            .iter()
            .position(|node| self.atom(node).is_some_and(|atom| atom.is(JOIN_CONDITION)));
        let Some(on) = on else {
            let header_tail = self.width_or_zero(content, tail);
            return Doc::Concat(vec![
                self.sequence(header, header_tail),
                self.sequence(content, tail),
            ]);
        };
        let (table, condition) = content.split_at(on);
        let hang = JOIN_CONDITION.len() + 1;
        let single = self.layout.connectors(condition).is_empty();
        // @NOTE: a comment that ends its line breaks here anyway, and `ON` then needs its place.
        let commented = table
            .last()
            .and_then(|node| self.atom(node))
            .is_some_and(Atom::ends_its_line);
        let condition = if single && !commented {
            let width = self.width(condition).map(|width| width + tail);
            let parts = vec![Doc::SoftHang(hang), self.sequence(condition, tail)];
            Doc::Group(Box::new(Doc::Concat(parts)), width)
        } else {
            Doc::Concat(vec![Doc::Hang(hang), self.terms(condition, tail)])
        };
        Doc::Concat(vec![
            self.sequence(header, 0),
            self.sequence(table, 0),
            condition,
        ])
    }

    /// Terms of a condition, each further one starting its line in the river.
    fn terms(&self, nodes: &[Node], tail: usize) -> Doc {
        let mut parts = Vec::new();
        let mut start = 0;
        for connector in self.layout.connectors(nodes) {
            parts.push(self.sequence(&nodes[start..connector], 0));
            if let Some(word) = self.atom(&nodes[connector]) {
                parts.push(Doc::Hang(hang_of(word)));
            }
            start = connector;
        }
        parts.push(self.sequence(&nodes[start..], tail));
        Doc::Concat(parts)
    }

    fn sequence(&self, nodes: &[Node], tail: usize) -> Doc {
        let mut parts = Vec::with_capacity(nodes.len());
        let mut following = tail;
        for node in nodes.iter().rev() {
            parts.push(self.node(node, following));
            following = match self.width(std::slice::from_ref(node)) {
                Some(width) => width + following,
                None => self.opening_width(node),
            };
        }
        parts.reverse();
        Doc::Concat(parts)
    }

    /// What a node that cannot be on one line still adds to the line it starts on.
    fn opening_width(&self, node: &Node) -> usize {
        match node {
            Node::Leaf(_) => 0,
            Node::Group { open, .. } | Node::Case { open, .. } => self.atom_width(*open),
        }
    }

    fn node(&self, node: &Node, tail: usize) -> Doc {
        match node {
            Node::Leaf(index) => Doc::Atom(*index),
            Node::Group { open, body, close } => {
                let width = self.width(std::slice::from_ref(node));
                self.brackets(*open, body, *close, width, tail)
            }
            Node::Case { open, body, close } => {
                let width = self.width(std::slice::from_ref(node));
                self.case(*open, body, *close, width.map(|width| width + tail))
            }
        }
    }

    fn brackets(
        &self,
        open: usize,
        body: &[Node],
        close: usize,
        width: Option<usize>,
        tail: usize,
    ) -> Doc {
        let after = self.atom_width(close) + tail;
        let framed = |content: Doc| Doc::Concat(vec![Doc::Atom(open), content, Doc::Atom(close)]);
        if self.layout.is_query(body) {
            return framed(Doc::Align(Place::Query, Box::new(self.query(body, after))));
        }
        let items = self.layout.items(body);
        let content = if items.len() > 1 {
            Doc::Concat(self.separated(items, after))
        } else if !self.layout.connectors(body).is_empty() {
            self.bracketed_terms(body, after)
        } else {
            return framed(self.sequence(body, after));
        };
        let content = framed(Doc::Align(Place::Bracket, Box::new(content)));
        Doc::Group(Box::new(content), width.map(|width| width + tail))
    }

    fn bracketed_terms(&self, nodes: &[Node], tail: usize) -> Doc {
        let mut parts = Vec::new();
        let mut start = 0;
        for connector in self.layout.connectors(nodes) {
            parts.push(self.sequence(&nodes[start..connector], 0));
            parts.push(Doc::Soft);
            start = connector;
        }
        parts.push(self.sequence(&nodes[start..], tail));
        Doc::Concat(parts)
    }

    /// `WHEN` and `ELSE` stand under the first `WHEN`, and `END` under `CASE`.
    fn case(&self, open: usize, body: &[Node], close: usize, width: Option<usize>) -> Doc {
        let starts_branch = |node: &Node| {
            self.atom(node)
                .is_some_and(|atom| atom.is("when") || atom.is("else"))
        };
        let first = body.iter().position(starts_branch).unwrap_or(body.len());
        let (operand, rest) = body.split_at(first);
        let mut branches = Vec::new();
        let mut start = 0;
        for next in 1..=rest.len() {
            if next < rest.len() && !starts_branch(&rest[next]) {
                continue;
            }
            if start > 0 {
                branches.push(Doc::Soft);
            }
            branches.push(self.sequence(&rest[start..next], 0));
            start = next;
        }
        let content = Doc::Concat(vec![
            Doc::Atom(open),
            self.sequence(operand, 0),
            Doc::Align(Place::Column, Box::new(Doc::Concat(branches))),
            Doc::Soft,
            Doc::Atom(close),
        ]);
        let content = Doc::Align(Place::Column, Box::new(content));
        Doc::Group(Box::new(content), width)
    }

    fn atom_width(&self, index: usize) -> usize {
        let printer = &self.layout.printer;
        printer.atoms[index].text.chars().count() + usize::from(printer.spaces[index])
    }

    fn width_or_zero(&self, nodes: &[Node], tail: usize) -> usize {
        self.width(nodes).map_or(0, |width| width + tail)
    }

    fn joined_width(&self, header: &[Node], content: &[Node], tail: usize) -> Option<usize> {
        let header = self.width(header)?;
        Some(header + self.width(content)? + tail)
    }

    /// The columns `nodes` take on one line, `None` when they cannot be on one.
    fn width(&self, nodes: &[Node]) -> Option<usize> {
        if nodes.iter().any(|node| self.holds_query(node)) {
            return None;
        }
        let Some((start, end)) = nodes.first().zip(nodes.last()) else {
            return Some(0);
        };
        let (start, end) = (first_index(start), last_index(end));
        let printer = &self.layout.printer;
        let mut total = 0;
        for index in start..=end {
            let atom = &printer.atoms[index];
            // @NOTE: the river itself may break after a `/* */` comment, so a break there must
            // not change what a second pass measures.
            let ends_early = atom.kind == TokenKind::LineComment && index != end;
            let continues = atom.kind == TokenKind::String && printer.continues_string(index);
            if ends_early || continues || atom.owns_its_line() || atom.text.contains('\n') {
                return None;
            }
            total += self.atom_width(index);
        }
        Some(total)
    }

    fn holds_query(&self, node: &Node) -> bool {
        match node {
            Node::Leaf(_) => false,
            Node::Group { body, .. } if self.layout.is_query(body) => true,
            Node::Group { body, .. } | Node::Case { body, .. } => {
                body.iter().any(|node| self.holds_query(node))
            }
        }
    }
}

/// How far left of the content a word starts when it ends at the river.
fn hang_of(word: &Atom) -> usize {
    word.text.chars().count() + 1
}

fn first_index(node: &Node) -> usize {
    match node {
        Node::Leaf(index) => *index,
        Node::Group { open, .. } | Node::Case { open, .. } => *open,
    }
}

fn last_index(node: &Node) -> usize {
    match node {
        Node::Leaf(index) => *index,
        Node::Group { close, .. } | Node::Case { close, .. } => *close,
    }
}
