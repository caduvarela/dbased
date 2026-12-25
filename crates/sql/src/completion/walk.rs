//! One parenthesis level: its `WITH` list, its branches, and the way down to the cursor.

use super::clause::{Block, Visible};
use super::outputs::{capped, query_outputs, with_list_columns};
use super::table::all_relations;
use super::tree::{Group, Node, Tree};
use super::{Cte, Name, Place, Relation, Scope};

pub(super) struct Found {
    pub(super) place: Place,
    pub(super) scopes: Vec<Scope>,
    pub(super) ctes: Vec<Cte>,
    pub(super) listed: Vec<Name>,
    pub(super) excluded: Option<Relation>,
}

pub(super) fn context(tree: &Tree) -> Found {
    let mut ctes = Vec::new();
    let mut found = level(&tree.nodes, &mut ctes, Vec::new());
    if found.place == Place::Unknown {
        let relations = all_relations(&tree.nodes);
        found.scopes = vec![Scope { relations }];
    }
    found
}

/// The context of the cursor, which `nodes` holds. `outer` are the scopes around, innermost
/// first.
fn level<'a>(nodes: &[Node<'a>], ctes: &mut Vec<Cte>, outer: Vec<Scope>) -> Found {
    let base = ctes.len();
    let with = read_with(nodes, ctes);
    match with.cursor_in {
        WithCursor::Body(body) => return level(&body.nodes, ctes, outer),
        WithCursor::Header => return without_relations(Place::NewName, ctes, outer),
        WithCursor::Elsewhere => {}
    }
    let rest = nodes.get(with.end..).unwrap_or_default();
    let segment = segment_with_cursor(rest);
    // @NOTE: a second `SELECT` is another statement being typed, so no `WITH` name reaches it.
    if segment.starts_anew {
        ctes.truncate(base);
    }
    let Block {
        relations,
        target,
        listed,
        cursor,
        ..
    } = Block::read(segment.nodes, ctes);
    let Some(cursor) = cursor else {
        return without_relations(Place::Unknown, ctes, outer);
    };
    let relations = match cursor.visible {
        Visible::Block => relations,
        Visible::Target => target.clone().into_iter().collect(),
        Visible::Nothing => Vec::new(),
    };
    let mut scopes = vec![Scope { relations }];
    scopes.extend(
        outer
            .into_iter()
            .filter(|scope| !scope.relations.is_empty()),
    );
    if let Some(subquery) = cursor.subquery {
        return level(subquery, ctes, scopes);
    }
    Found {
        place: cursor.place,
        scopes,
        ctes: ctes.clone(),
        listed,
        excluded: cursor
            .excluded
            .then_some(target)
            .flatten()
            .map(|target| Relation {
                alias: Some(Name {
                    text: "excluded".to_owned(),
                    quoted: false,
                }),
                source: target.source,
            }),
    }
}

fn without_relations(place: Place, ctes: &[Cte], outer: Vec<Scope>) -> Found {
    Found {
        place,
        scopes: outer,
        ctes: ctes.to_vec(),
        listed: Vec::new(),
        excluded: None,
    }
}

pub(super) enum WithCursor<'t, 'a> {
    Body(&'t Group<'a>),
    /// On the name or the column list of a `WITH` entry.
    Header,
    Elsewhere,
}

pub(super) struct With<'t, 'a> {
    /// Where the statement after the list begins.
    pub(super) end: usize,
    pub(super) cursor_in: WithCursor<'t, 'a>,
}

/// Reads `WITH a AS (...), b (x) AS (...)` and adds the names before the cursor to `ctes`.
pub(super) fn read_with<'t, 'a>(nodes: &'t [Node<'a>], ctes: &mut Vec<Cte>) -> With<'t, 'a> {
    let done = |end, cursor_in| With { end, cursor_in };
    if !nodes.first().is_some_and(|node| node.is_word("with")) {
        return done(0, WithCursor::Elsewhere);
    }
    let mut index = 1;
    let recursive = nodes
        .get(index)
        .is_some_and(|node| node.is_word("recursive"));
    index += usize::from(recursive);
    loop {
        if matches!(nodes.get(index), Some(Node::Cursor)) {
            return done(index + 1, WithCursor::Header);
        }
        let Some(name) = nodes.get(index).and_then(Node::name) else {
            return done(index, WithCursor::Elsewhere);
        };
        index += 1;
        let mut columns = None;
        if let Some(Node::Group(list)) = nodes.get(index) {
            if list.holds_cursor {
                return done(index + 1, WithCursor::Header);
            }
            columns = Some(with_list_columns(&list.nodes));
            index += 1;
        }
        while nodes
            .get(index)
            .is_some_and(|node| node.is_one_of(&["as", "not", "materialized"]))
        {
            index += 1;
        }
        if matches!(nodes.get(index), Some(Node::Cursor)) {
            return done(index + 1, WithCursor::Header);
        }
        let Some(Node::Group(body)) = nodes.get(index) else {
            return done(index, WithCursor::Elsewhere);
        };
        // @NOTE: a recursive name is visible in its own body.
        if recursive {
            ctes.push(Cte {
                name: name.clone(),
                outputs: columns.clone().unwrap_or_default(),
            });
        }
        if body.holds_cursor {
            return done(index + 1, WithCursor::Body(body));
        }
        if recursive {
            ctes.pop();
        }
        let outputs = columns.unwrap_or_else(|| capped(query_outputs(&body.nodes, ctes)));
        ctes.push(Cte { name, outputs });
        index += 1;
        if !matches!(nodes.get(index), Some(Node::Comma)) {
            return done(index, WithCursor::Elsewhere);
        }
        index += 1;
    }
}

pub(super) struct Segment<'t, 'a> {
    pub(super) nodes: &'t [Node<'a>],
    /// Begun by a second `SELECT` with no set operator before it.
    pub(super) starts_anew: bool,
}

/// The branches of a level: split at set operators, and softly at a second `SELECT`.
pub(super) fn segments<'t, 'a>(nodes: &'t [Node<'a>]) -> Vec<Segment<'t, 'a>> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut starts_anew = false;
    let mut selected = false;
    for (index, node) in nodes.iter().enumerate() {
        let after_dot = index > 0 && matches!(nodes[index - 1], Node::Dot);
        if after_dot {
            continue;
        }
        let set_operator = node.is_one_of(&["union", "intersect", "except"]);
        let second_select = selected && node.is_word("select");
        if set_operator || second_select {
            found.push(Segment {
                nodes: &nodes[start..index],
                starts_anew,
            });
            start = index + usize::from(set_operator);
            starts_anew = second_select || starts_anew;
            selected = false;
        }
        if node.is_word("select") {
            selected = true;
        }
    }
    found.push(Segment {
        nodes: &nodes[start..],
        starts_anew,
    });
    for segment in &mut found {
        let skipped = segment
            .nodes
            .iter()
            .take_while(|node| node.is_one_of(&["all", "distinct"]))
            .count();
        segment.nodes = &segment.nodes[skipped..];
    }
    found
}

fn segment_with_cursor<'t, 'a>(nodes: &'t [Node<'a>]) -> Segment<'t, 'a> {
    segments(nodes)
        .into_iter()
        .find(|segment| segment.nodes.iter().any(Node::holds_cursor))
        .unwrap_or(Segment {
            nodes,
            starts_anew: false,
        })
}

/// Whether the parentheses hold a query of their own.
pub(super) fn is_query(group: &Group) -> bool {
    match group.nodes.first() {
        Some(Node::Group(inner)) => is_query(inner),
        Some(node) => node.is_one_of(&["select", "with"]),
        None => false,
    }
}
