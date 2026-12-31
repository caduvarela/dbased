//! Decides where a statement may break: clauses, lists, conditions, brackets and `CASE`.

use super::atom::Atom;
use super::clause::{ClauseKind, header_at};
use super::render::{Doc, Printer};
use super::tree::Node;

const QUERY_STARTS: [&str; 5] = ["select", "with", "insert", "update", "delete"];

pub(super) struct Layout<'a, 'b> {
    pub printer: Printer<'a, 'b>,
}

#[derive(Clone, Copy)]
pub(super) struct Clause<'n> {
    pub kind: Option<ClauseKind>,
    /// Own-line comments written above the keywords.
    pub comments: &'n [Node],
    pub header: &'n [Node],
    pub content: &'n [Node],
}

impl<'a> Layout<'a, '_> {
    pub fn atom(&self, node: &Node) -> Option<&Atom<'a>> {
        match node {
            Node::Leaf(index) => Some(&self.printer.atoms[*index]),
            _ => None,
        }
    }

    fn first_significant<'n>(&self, nodes: &'n [Node]) -> Option<&'n Node> {
        nodes
            .iter()
            .find(|node| !self.atom(node).is_some_and(Atom::is_comment))
    }

    pub fn is_query(&self, body: &[Node]) -> bool {
        match self.first_significant(body) {
            Some(Node::Group { body, .. }) => self.is_query(body),
            Some(node) => self
                .atom(node)
                .is_some_and(|atom| atom.is_any(&QUERY_STARTS)),
            None => false,
        }
    }

    /// Splits a query into clauses, one a line. A fragment with no clause reads as a condition.
    pub fn query(&self, nodes: &[Node]) -> Doc {
        let clauses = self.clauses(nodes);
        let fragment = clauses.len() == 1 && clauses[0].header.is_empty();
        let mut parts = Vec::new();
        for clause in clauses {
            parts.push(Doc::Hard);
            parts.extend(clause.comments.iter().map(|node| self.node(node)));
            match clause.kind {
                Some(kind) => parts.push(self.clause(&clause, kind)),
                None if fragment => parts.push(self.condition(clause.content)),
                None => parts.push(self.sequence(clause.content)),
            }
        }
        Doc::Concat(parts)
    }

    pub fn clauses<'n>(&self, nodes: &'n [Node]) -> Vec<Clause<'n>> {
        let mut starts = Vec::new();
        let mut position = 0;
        while position < nodes.len() {
            match header_at(self.printer.atoms, nodes, position) {
                Some(header) => {
                    let end = (position + header.length).min(nodes.len());
                    starts.push((
                        self.comments_start(nodes, position),
                        position,
                        end,
                        header.kind,
                    ));
                    position = end;
                }
                None => position += 1,
            }
        }
        let mut clauses = Vec::new();
        let first = starts.first().map_or(nodes.len(), |start| start.0);
        if first > 0 {
            clauses.push(Clause {
                kind: None,
                comments: &[],
                header: &[],
                content: &nodes[..first],
            });
        }
        for (index, &(comments, header, content, kind)) in starts.iter().enumerate() {
            let end = starts.get(index + 1).map_or(nodes.len(), |next| next.0);
            clauses.push(Clause {
                kind: Some(kind),
                comments: &nodes[comments..header],
                header: &nodes[header..content],
                content: &nodes[content..end.max(content)],
            });
        }
        clauses
    }

    pub fn comments_start(&self, nodes: &[Node], position: usize) -> usize {
        let owned = nodes[..position]
            .iter()
            .rev()
            .take_while(|node| self.atom(node).is_some_and(Atom::owns_its_line))
            .count();
        position - owned
    }

    fn clause(&self, clause: &Clause, kind: ClauseKind) -> Doc {
        let content = match kind {
            ClauseKind::Condition => self.condition(clause.content),
            ClauseKind::Other => self.sequence(clause.content),
            ClauseKind::List => return self.list(clause.header, clause.content),
        };
        Doc::Concat(vec![self.sequence(clause.header), content])
    }

    /// Keywords and their comma separated items, on one line when they fit.
    pub fn list(&self, header: &[Node], content: &[Node]) -> Doc {
        let header = self.sequence(header);
        let items = self.items(content);
        if items.len() < 2 {
            return Doc::Concat(vec![header, self.sequence(content)]);
        }
        let list = self.separated(items);
        let content = Doc::Indent(Box::new(Doc::Concat(vec![Doc::Soft, list])));
        self.printer.group(Doc::Concat(vec![header, content]))
    }

    /// Splits at top-level commas, which stay at the end of their item.
    pub fn items<'n>(&self, nodes: &'n [Node]) -> Vec<&'n [Node]> {
        nodes
            .split_inclusive(|node| self.atom(node).is_some_and(|atom| atom.text == ","))
            .collect()
    }

    fn separated(&self, items: Vec<&[Node]>) -> Doc {
        let mut parts = Vec::new();
        for (index, item) in items.into_iter().enumerate() {
            if index > 0 {
                parts.push(Doc::Soft);
            }
            parts.push(self.sequence(item));
        }
        Doc::Concat(parts)
    }

    /// Where the `AND` / `OR` that join terms are; the `AND` of a `BETWEEN` is not one.
    pub fn connectors(&self, nodes: &[Node]) -> Vec<usize> {
        let mut connectors = Vec::new();
        let mut between = false;
        for (position, node) in nodes.iter().enumerate() {
            let Some(atom) = self.atom(node) else {
                continue;
            };
            if atom.is("between") {
                between = true;
            } else if atom.is("and") && between {
                between = false;
            } else if (atom.is("and") || atom.is("or")) && position > 0 {
                connectors.push(position);
            }
        }
        connectors
    }

    fn terms(&self, nodes: &[Node], line_break: fn() -> Doc) -> Vec<Doc> {
        let mut parts = Vec::new();
        let mut start = 0;
        for connector in self.connectors(nodes) {
            parts.push(self.sequence(&nodes[start..connector]));
            parts.push(line_break());
            start = connector;
        }
        parts.push(self.sequence(&nodes[start..]));
        parts
    }

    pub fn condition(&self, nodes: &[Node]) -> Doc {
        let mut parts = self.terms(nodes, || Doc::Hard);
        let first = parts.remove(0);
        Doc::Concat(vec![first, Doc::Indent(Box::new(Doc::Concat(parts)))])
    }

    pub fn sequence(&self, nodes: &[Node]) -> Doc {
        Doc::Concat(nodes.iter().map(|node| self.node(node)).collect())
    }

    fn node(&self, node: &Node) -> Doc {
        match node {
            Node::Leaf(index) => Doc::Atom(*index),
            Node::Group { open, body, close } => self.brackets(*open, body, *close),
            Node::Case { open, body, close } => self.case(*open, body, *close),
        }
    }

    fn brackets(&self, open: usize, body: &[Node], close: usize) -> Doc {
        if self.is_query(body) {
            let query = Doc::Indent(Box::new(self.query(body)));
            return Doc::Concat(vec![Doc::Atom(open), query, Doc::Hard, Doc::Atom(close)]);
        }
        let items = self.items(body);
        let content = if items.len() > 1 {
            self.separated(items)
        } else if !self.connectors(body).is_empty() {
            Doc::Concat(self.terms(body, || Doc::Soft))
        } else {
            let content = self.sequence(body);
            return Doc::Concat(vec![Doc::Atom(open), content, Doc::Atom(close)]);
        };
        let content = Doc::Indent(Box::new(Doc::Concat(vec![Doc::Soft, content])));
        self.printer.group(Doc::Concat(vec![
            Doc::Atom(open),
            content,
            Doc::Soft,
            Doc::Atom(close),
        ]))
    }

    /// The column and constraint definitions of a `CREATE TABLE`, one a line.
    pub fn definitions(&self, open: usize, body: &[Node], close: usize) -> Doc {
        let mut parts = Vec::new();
        for item in self.items(body) {
            parts.push(Doc::Hard);
            parts.push(self.sequence(item));
        }
        let content = Doc::Indent(Box::new(Doc::Concat(parts)));
        Doc::Concat(vec![Doc::Atom(open), content, Doc::Hard, Doc::Atom(close)])
    }

    fn case(&self, open: usize, body: &[Node], close: usize) -> Doc {
        let mut parts = Vec::new();
        for node in body {
            let starts_branch = self
                .atom(node)
                .is_some_and(|atom| atom.is("when") || atom.is("else"));
            if starts_branch {
                parts.push(Doc::Soft);
            }
            parts.push(self.node(node));
        }
        let branches = Doc::Indent(Box::new(Doc::Concat(parts)));
        self.printer.group(Doc::Concat(vec![
            Doc::Atom(open),
            branches,
            Doc::Soft,
            Doc::Atom(close),
        ]))
    }
}
