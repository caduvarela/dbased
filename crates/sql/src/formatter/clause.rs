//! Recognises the words that start a clause of a query.

use super::atom::Atom;
use super::tree::Node;
use crate::token::TokenKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ClauseKind {
    /// Comma separated items.
    List,
    /// Terms joined by `AND` / `OR`.
    Condition,
    Other,
}

pub(super) struct Header {
    pub kind: ClauseKind,
    /// How many nodes, comments included, the keywords take.
    pub length: usize,
}

const JOIN_MODIFIERS: [&str; 6] = ["natural", "inner", "left", "right", "full", "cross"];

/// The words of the nodes around one position, comments skipped.
struct Words<'a, 'b> {
    atoms: &'b [Atom<'a>],
    nodes: &'b [Node],
}

impl<'a> Words<'a, '_> {
    fn atom(&self, node: &Node) -> Option<&Atom<'a>> {
        match node {
            Node::Leaf(index) => Some(&self.atoms[*index]),
            _ => None,
        }
    }

    fn is_comment(&self, node: &Node) -> bool {
        self.atom(node).is_some_and(Atom::is_comment)
    }

    /// The last atom before `position`; a bracket or `CASE` counts as its closing atom.
    fn previous(&self, position: usize) -> Option<&Atom<'a>> {
        let node = self.nodes[..position]
            .iter()
            .rev()
            .find(|node| !self.is_comment(node))?;
        match node {
            Node::Leaf(index) => Some(&self.atoms[*index]),
            Node::Group { close, .. } | Node::Case { close, .. } => Some(&self.atoms[*close]),
        }
    }

    /// How many nodes from `position` spell `words`.
    fn spell(&self, position: usize, words: &[&str]) -> Option<usize> {
        let mut index = position;
        for word in words {
            while self
                .nodes
                .get(index)
                .is_some_and(|node| self.is_comment(node))
            {
                index += 1;
            }
            if !self.atom(self.nodes.get(index)?)?.is(word) {
                return None;
            }
            index += 1;
        }
        Some(index - position)
    }

    fn first_of(&self, position: usize, options: &[&[&str]]) -> Option<usize> {
        options.iter().find_map(|words| self.spell(position, words))
    }
}

/// The clause that starts at `nodes[position]`, if one does.
pub(super) fn header_at(atoms: &[Atom], nodes: &[Node], position: usize) -> Option<Header> {
    let words = Words { atoms, nodes };
    let atom = words.atom(nodes.get(position)?)?;
    if atom.kind != TokenKind::Word {
        return None;
    }
    let previous = words.previous(position);
    if previous.is_some_and(|previous| previous.text == "." || previous.is("as"))
        && !atom.is_any(&["select", "with", "values"])
    {
        return None;
    }
    let (kind, length) = match atom.text.to_ascii_lowercase().as_str() {
        "select" => (ClauseKind::List, select_length(&words, position)?),
        "where" | "having" => (ClauseKind::Condition, 1),
        "from" => (ClauseKind::List, from_length(previous)?),
        "group" | "order" => (
            ClauseKind::List,
            words.spell(position, &[&atom.text.to_ascii_lowercase(), "by"])?,
        ),
        "returning" => (ClauseKind::List, after_value(previous)?),
        "set" => (ClauseKind::List, set_length(&words, position)?),
        "values" => (ClauseKind::List, values_length(previous)?),
        "with" => (
            ClauseKind::List,
            words.first_of(position, &[&["with", "recursive"], &["with"]])?,
        ),
        "limit" | "window" => (ClauseKind::Other, 1),
        "fetch" => (
            ClauseKind::Other,
            words.first_of(position, &[&["fetch", "first"], &["fetch", "next"]])?,
        ),
        "offset" => (ClauseKind::Other, after_value(previous)?),
        "union" | "intersect" | "except" => (
            ClauseKind::Other,
            words.first_of(
                position,
                &[
                    &[&atom.text.to_ascii_lowercase(), "all"],
                    &[&atom.text.to_ascii_lowercase()],
                ],
            )?,
        ),
        "for" => (
            ClauseKind::Other,
            words.first_of(
                position,
                &[&["for", "update"], &["for", "share"], &["for", "no"]],
            )?,
        ),
        "insert" | "replace" => (ClauseKind::Other, insert_length(&words, position)?),
        "update" => (ClauseKind::Other, verb_length(previous)?),
        "delete" => (
            ClauseKind::Other,
            verb_length(previous)
                .and(words.first_of(position, &[&["delete", "from"], &["delete"]]))?,
        ),
        "on" => (
            ClauseKind::Other,
            words.first_of(
                position,
                &[&["on", "duplicate", "key", "update"], &["on", "conflict"]],
            )?,
        ),
        "do" => (
            ClauseKind::List,
            words.first_of(position, &[&["do", "update", "set"], &["do", "nothing"]])?,
        ),
        _ => (
            ClauseKind::Condition,
            join_length(&words, position, previous)?,
        ),
    };
    let kind = match atom.is("on") && length >= 4 {
        true => ClauseKind::List,
        false => kind,
    };
    Some(Header { kind, length })
}

fn select_length(words: &Words, position: usize) -> Option<usize> {
    // @NOTE: `DISTINCT ON (...)` keeps its parentheses on the line of `SELECT`.
    let distinct_on = words.spell(position, &["select", "distinct", "on"]);
    distinct_on.map(|length| length + 1).or_else(|| {
        words.first_of(
            position,
            &[&["select", "distinct"], &["select", "all"], &["select"]],
        )
    })
}

/// `IS DISTINCT FROM` is a comparison.
fn from_length(previous: Option<&Atom>) -> Option<usize> {
    let comparison = previous.is_some_and(|previous| previous.is("distinct"));
    (!comparison).then_some(1)
}

fn after_value(previous: Option<&Atom>) -> Option<usize> {
    let expects_value = previous.is_some_and(|previous| {
        previous.kind == TokenKind::Operator
            || previous.text == ","
            || previous.is_any(&["select", "where", "and", "or", "by", "set"])
    });
    (!expects_value).then_some(1)
}

fn set_length(words: &Words, position: usize) -> Option<usize> {
    let starts = words.previous(position).is_none();
    let target = words.nodes[..position].iter().any(|node| {
        words
            .atom(node)
            .is_some_and(|atom| atom.is_any(&["update", "insert", "replace"]))
    });
    let character_set = words
        .previous(position)
        .is_some_and(|previous| previous.is("character"));
    (!character_set && (starts || target)).then_some(1)
}

fn values_length(previous: Option<&Atom>) -> Option<usize> {
    let inside = previous.is_some_and(|previous| {
        // @NOTE: `DEFAULT VALUES` is one thing, and `VALUES(a)` may be a function.
        previous.kind == TokenKind::Operator || previous.text == "," || previous.is("default")
    });
    (!inside).then_some(1)
}

fn verb_length(previous: Option<&Atom>) -> Option<usize> {
    let starts = previous.is_none_or(|previous| {
        previous.text == ")" || previous.is("explain") || previous.is("analyze")
    });
    starts.then_some(1)
}

fn insert_length(words: &Words, position: usize) -> Option<usize> {
    verb_length(words.previous(position))?;
    // @NOTE: MySQL and SQLite take modifiers such as `IGNORE` or `OR REPLACE` before `INTO`.
    (2..=4).find(|&length| {
        words
            .nodes
            .get(position + length - 1)
            .and_then(|node| words.atom(node))
            .is_some_and(|atom| atom.is("into"))
    })
}

fn join_length(words: &Words, position: usize, previous: Option<&Atom>) -> Option<usize> {
    if previous.is_some_and(|previous| previous.is_any(&JOIN_MODIFIERS) || previous.is("outer")) {
        return None;
    }
    let mut index = position;
    while let Some(atom) = words.nodes.get(index).and_then(|node| words.atom(node)) {
        if atom.is("join") || atom.is("straight_join") {
            return Some(index - position + 1);
        }
        let modifier = atom.is_any(&JOIN_MODIFIERS) || atom.is("outer") || atom.is_comment();
        if !modifier {
            return None;
        }
        index += 1;
    }
    None
}
