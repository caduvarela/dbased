//! The statement as nested parentheses, with the word at the cursor as one node.

use super::Name;
use super::cursor::{Located, unquoted};
use crate::token::{Token, TokenKind};

/// Deeper parentheses are read as if they were not there, which keeps recursion bounded.
const MAX_DEPTH: usize = 64;

pub(super) enum Node<'a> {
    Word(&'a str),
    /// The name as written, quotes included.
    Quoted(&'a str),
    /// A string, number or parameter.
    Literal,
    Operator(&'a str),
    Comma,
    Dot,
    /// Stands for the word being typed, its qualifier included.
    Cursor,
    Group(Group<'a>),
}

pub(super) struct Group<'a> {
    pub(super) nodes: Vec<Node<'a>>,
    pub(super) holds_cursor: bool,
}

impl<'a> Node<'a> {
    pub(super) fn word(&self) -> Option<&'a str> {
        match self {
            Node::Word(word) => Some(word),
            _ => None,
        }
    }

    pub(super) fn is_word(&self, expected: &str) -> bool {
        self.word()
            .is_some_and(|word| word.eq_ignore_ascii_case(expected))
    }

    pub(super) fn is_one_of(&self, expected: &[&str]) -> bool {
        self.word().is_some_and(|word| is_one_of(word, expected))
    }

    pub(super) fn name(&self) -> Option<Name> {
        match self {
            Node::Word(word) => Some(Name {
                text: (*word).to_owned(),
                quoted: false,
            }),
            Node::Quoted(text) => Some(unquoted(text)),
            _ => None,
        }
    }

    pub(super) fn holds_cursor(&self) -> bool {
        match self {
            Node::Cursor => true,
            Node::Group(group) => group.holds_cursor,
            _ => false,
        }
    }
}

pub(super) fn is_one_of(word: &str, expected: &[&str]) -> bool {
    expected
        .iter()
        .any(|known| word.eq_ignore_ascii_case(known))
}

pub(super) struct Tree<'a> {
    pub(super) nodes: Vec<Node<'a>>,
}

struct Builder<'a> {
    // @NOTE: the groups still open, outermost first; the first is the statement itself.
    open: Vec<Group<'a>>,
    ignored_depth: usize,
}

impl<'a> Builder<'a> {
    fn push(&mut self, node: Node<'a>) {
        if let Some(group) = self.open.last_mut() {
            group.holds_cursor |= node.holds_cursor();
            group.nodes.push(node);
        }
    }

    fn token(&mut self, statement: &'a str, token: Token) {
        let text = token.text(statement);
        match token.kind {
            TokenKind::Word => self.push(Node::Word(text)),
            TokenKind::QuotedIdentifier => self.push(Node::Quoted(text)),
            TokenKind::String
            | TokenKind::DollarString
            | TokenKind::Number
            | TokenKind::Parameter(_) => self.push(Node::Literal),
            _ => match text {
                "(" => self.open_group(),
                ")" => self.close_group(),
                "," => self.push(Node::Comma),
                "." => self.push(Node::Dot),
                ";" => {}
                _ => self.push(Node::Operator(text)),
            },
        }
    }

    fn open_group(&mut self) {
        if self.open.len() > MAX_DEPTH {
            self.ignored_depth += 1;
            return;
        }
        self.open.push(Group {
            nodes: Vec::new(),
            holds_cursor: false,
        });
    }

    fn close_group(&mut self) {
        if self.ignored_depth > 0 {
            self.ignored_depth -= 1;
            return;
        }
        // @NOTE: a stray `)` leaves the statement itself open.
        if self.open.len() < 2 {
            return;
        }
        if let Some(group) = self.open.pop() {
            self.push(Node::Group(group));
        }
    }
}

impl<'a> Tree<'a> {
    pub(super) fn build(statement: &'a str, located: &Located) -> Self {
        let mut builder = Builder {
            open: vec![Group {
                nodes: Vec::new(),
                holds_cursor: false,
            }],
            ignored_depth: 0,
        };
        let (before, after) = located.tokens.split_at(located.cursor_at);
        for token in before {
            builder.token(statement, *token);
        }
        builder.push(Node::Cursor);
        for token in after {
            builder.token(statement, *token);
        }
        builder.ignored_depth = 0;
        while builder.open.len() > 1 {
            builder.close_group();
        }
        Self {
            nodes: builder
                .open
                .pop()
                .map(|group| group.nodes)
                .unwrap_or_default(),
        }
    }
}
