//! Says what kind of statement a text is and formats it, or leaves it whole: a statement is
//! never formatted in part.

use super::atom::{Atom, atoms};
use super::casing::{EXPLAIN_WORDS, keep_possible_names, keywords};
use super::layout::Layout;
use super::merge;
use super::render::{Doc, Printer};
use super::river;
use super::spacing::spaces;
use super::tree::{self, Node};
use super::{FormatLayout, FormatStyle, KeywordCase};
use crate::indentation::Indentation;
use crate::scanner::tokenize;
use crate::token::{Dialect, TokenKind};

/// Statements whose syntax is not covered here.
#[rustfmt::skip]
const NOT_COVERED: [&str; 57] = [
    "abort", "alter", "analyze", "attach", "call", "checkpoint", "close", "cluster", "comment",
    "copy", "deallocate", "declare", "delimiter", "describe", "desc", "detach", "discard", "do",
    "drop", "execute", "fetch", "flush", "grant", "handler", "import", "kill", "listen", "load",
    "lock", "move", "notify", "optimize", "pragma", "prepare", "purge", "refresh", "reindex",
    "release", "rename", "repair", "reset", "revoke", "savepoint", "security", "set", "show",
    "shutdown", "table", "truncate", "unlisten", "unlock", "use", "vacuum", "check", "checksum",
    "reassign", "xa",
];
const TRANSACTION_WORDS: [&str; 7] = [
    "begin",
    "commit",
    "end",
    "rollback",
    "start",
    "transaction",
    "work",
];
const EXPLAINABLE: [&str; 7] = [
    "delete", "insert", "merge", "replace", "select", "update", "with",
];
const ROUTINE_KINDS: [&str; 4] = ["event", "function", "procedure", "trigger"];
const CREATABLE: [&str; 3] = ["index", "table", "view"];
// @NOTE: enough for `CREATE OR REPLACE DEFINER = user@host VIEW`.
const WORDS_BEFORE_KIND: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A query, a data change, or a fragment of one.
    Query,
    Create,
    Merge,
    Transaction,
}

/// The formatted statement and whether its terminator needs a new line; `None` for one that
/// must stay as it is.
pub(super) fn format_statement(
    text: &str,
    dialect: Dialect,
    line_ending: &'static str,
    style: FormatStyle,
) -> Option<(String, bool)> {
    let atoms = atoms(text, dialect);
    if atoms.iter().any(|atom| atom.kind == TokenKind::Unknown) || is_unterminated(&atoms, dialect)
    {
        return None;
    }
    let kind = classify(&atoms)?;
    let nodes = tree::build(&atoms)?;
    let spaces = spaces(&atoms);
    let mut keywords = keywords(&atoms, dialect);
    if style.keywords == KeywordCase::Lower {
        keep_possible_names(&atoms, &mut keywords);
    }
    if kind == Kind::Transaction {
        for (flag, atom) in keywords.iter_mut().zip(&atoms) {
            *flag = atom.kind == TokenKind::Word;
        }
    }
    let river = kind == Kind::Query && style.layout == FormatLayout::River;
    // @NOTE: a river of tabs would break at another width.
    let indentation = match river {
        true => Indentation::default(),
        false => style.indentation,
    };
    let layout = Layout {
        printer: Printer {
            atoms: &atoms,
            spaces: &spaces,
            keywords: &keywords,
            keyword_case: style.keywords,
            line_ending,
            indentation,
        },
    };
    let doc = match kind {
        Kind::Query if river => river::layout(&layout, &nodes),
        Kind::Query => layout.query(&nodes),
        Kind::Create => create(&layout, &atoms, &nodes),
        Kind::Merge => merge::layout(&layout, &nodes)?,
        Kind::Transaction => layout.sequence(&nodes),
    };
    Some(layout.printer.print(&doc))
}

fn classify(atoms: &[Atom]) -> Option<Kind> {
    let words: Vec<&Atom> = atoms
        .iter()
        .filter(|atom| !atom.is_comment() && atom.text != "(")
        .collect();
    let head = *words.first()?;
    if head.is_any(&TRANSACTION_WORDS) {
        let only = words.iter().all(|atom| atom.is_any(&TRANSACTION_WORDS));
        return only.then_some(Kind::Transaction);
    }
    // @NOTE: a fragment may start with a column that has the name of a verb.
    let lists = words
        .get(1)
        .is_some_and(|next| matches!(next.text, "," | "=" | "."));
    if head.is_any(&NOT_COVERED) && !lists {
        return None;
    }
    if head.is("create") {
        return is_covered_creation(&words).then_some(Kind::Create);
    }
    if head.is("explain") {
        let explained = words.iter().find(|atom| !atom.is_any(&EXPLAIN_WORDS))?;
        return explained.is_any(&EXPLAINABLE).then_some(Kind::Query);
    }
    // @NOTE: a `MERGE` after a `WITH` list has no layout here.
    if head.is("with") && words.iter().any(|atom| atom.is("matched")) {
        return None;
    }
    if head.is("merge") {
        return Some(Kind::Merge);
    }
    Some(Kind::Query)
}

fn is_covered_creation(words: &[&Atom]) -> bool {
    let start = &words[..words.len().min(WORDS_BEFORE_KIND)];
    let kind = start
        .iter()
        .find(|atom| atom.is_any(&CREATABLE) || atom.is_any(&ROUTINE_KINDS));
    kind.is_some_and(|atom| atom.is_any(&CREATABLE))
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
