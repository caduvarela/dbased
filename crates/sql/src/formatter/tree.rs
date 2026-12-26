//! Nests the atoms of a statement by brackets and `CASE ... END`.

use super::atom::{Atom, may_precede_end};
use crate::token::TokenKind;

// @NOTE: bounds the recursion of the layout on hostile input.
const MAX_DEPTH: usize = 64;

#[derive(Debug)]
pub(super) enum Node {
    Leaf(usize),
    Group {
        open: usize,
        body: Vec<Node>,
        close: usize,
    },
    Case {
        open: usize,
        body: Vec<Node>,
        close: usize,
    },
}

struct Frame {
    open: usize,
    is_case: bool,
    nodes: Vec<Node>,
}

/// `None` when the brackets do not match or nest too deeply.
pub(super) fn build(atoms: &[Atom]) -> Option<Vec<Node>> {
    let mut frames: Vec<Frame> = Vec::new();
    let mut top: Vec<Node> = Vec::new();
    for index in 0..atoms.len() {
        let atom = &atoms[index];
        let opens_case = atom.is("case") && !is_qualified(atoms, index);
        if matches!(atom.text, "(" | "[") && atom.kind == TokenKind::Punctuation || opens_case {
            if frames.len() == MAX_DEPTH {
                return None;
            }
            frames.push(Frame {
                open: index,
                is_case: opens_case,
                nodes: Vec::new(),
            });
            continue;
        }
        let closes_bracket = matches!(atom.text, ")" | "]") && atom.kind == TokenKind::Punctuation;
        if closes_bracket {
            // @NOTE: a `case` that found no `end` inside the brackets was a name.
            while frames.last().is_some_and(|frame| frame.is_case) {
                let frame = frames.pop()?;
                unwrap_case(frame, &mut frames, &mut top);
            }
        }
        let closes_case = atom.is("end")
            && frames.last().is_some_and(|frame| frame.is_case)
            && !is_qualified(atoms, index)
            && index > 0
            && may_precede_end(&atoms[index - 1]);
        if closes_bracket || closes_case {
            let frame = frames.pop()?;
            let node = close(frame, index);
            current(&mut frames, &mut top).push(node);
            continue;
        }
        current(&mut frames, &mut top).push(Node::Leaf(index));
    }
    while let Some(frame) = frames.pop() {
        if !frame.is_case {
            return None;
        }
        unwrap_case(frame, &mut frames, &mut top);
    }
    Some(top)
}

fn current<'a>(frames: &'a mut [Frame], top: &'a mut Vec<Node>) -> &'a mut Vec<Node> {
    match frames.last_mut() {
        Some(frame) => &mut frame.nodes,
        None => top,
    }
}

fn close(frame: Frame, close: usize) -> Node {
    let (open, body) = (frame.open, frame.nodes);
    if frame.is_case {
        Node::Case { open, body, close }
    } else {
        Node::Group { open, body, close }
    }
}

fn unwrap_case(frame: Frame, frames: &mut [Frame], top: &mut Vec<Node>) {
    let parent = current(frames, top);
    parent.push(Node::Leaf(frame.open));
    parent.extend(frame.nodes);
}

fn is_qualified(atoms: &[Atom], index: usize) -> bool {
    let dot_before = index
        .checked_sub(1)
        .is_some_and(|before| atoms[before].text == ".");
    dot_before || atoms.get(index + 1).is_some_and(|atom| atom.text == ".")
}
