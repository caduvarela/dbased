//! `MERGE INTO ... USING ... ON ... WHEN [NOT] MATCHED ... THEN action`. Any other shape is
//! left as written.

use super::atom::Atom;
use super::layout::Layout;
use super::render::Doc;
use super::tree::Node;

pub(super) fn layout(layout: &Layout, nodes: &[Node]) -> Option<Doc> {
    let word = |position: usize, expected: &str| {
        nodes
            .get(position)
            .and_then(|node| layout.atom(node))
            .is_some_and(|atom| atom.is(expected))
    };
    let next = |position: usize| {
        (position + 1..nodes.len())
            .find(|&after| !layout.atom(&nodes[after]).is_some_and(Atom::is_comment))
    };
    let find = |from: usize, expected: &str| {
        (from..nodes.len()).find(|&position| word(position, expected))
    };
    let using = find(0, "using")?;
    let on = find(using, "on")?;
    let branches: Vec<usize> = (on..nodes.len())
        .filter(|&position| {
            word(position, "when")
                && next(position).is_some_and(|after| word(after, "matched") || word(after, "not"))
        })
        .collect();
    let returning = find(on, "returning");
    if !next(0).is_some_and(|after| word(after, "into")) || branches.is_empty() {
        return None;
    }
    let end = returning.unwrap_or(nodes.len());
    let starts: Vec<usize> = branches
        .iter()
        .chain(returning.iter())
        .map(|&position| layout.comments_start(nodes, position))
        .collect();
    let first = *starts.first()?;
    let using_start = layout.comments_start(nodes, using);
    let on_start = layout.comments_start(nodes, on);
    let mut parts = vec![
        layout.sequence(&nodes[..using_start]),
        Doc::Hard,
        layout.sequence(&nodes[using_start..on_start]),
        Doc::Hard,
        layout.condition(nodes.get(on_start..first)?),
    ];
    for (index, &start) in starts.iter().take(branches.len()).enumerate() {
        let stop = starts.get(index + 1).copied().unwrap_or(end);
        parts.push(Doc::Hard);
        parts.push(branch(layout, nodes.get(start..stop)?)?);
    }
    if let Some(position) = returning {
        let start = *starts.last()?;
        parts.push(Doc::Hard);
        parts.push(layout.sequence(&nodes[start..position]));
        parts.push(layout.list(&nodes[position..=position], &nodes[position + 1..]));
    }
    Some(Doc::Concat(parts))
}

/// One `WHEN ... THEN` line with its action indented below.
fn branch(layout: &Layout, nodes: &[Node]) -> Option<Doc> {
    let is = |node: &Node, word: &str| layout.atom(node).is_some_and(|atom| atom.is(word));
    // @NOTE: the `then` of a `CASE` in the condition is nested, so the first one here is ours.
    let then = nodes.iter().position(|node| is(node, "then"))?;
    let action = action(layout, &nodes[then + 1..])?;
    Some(Doc::Concat(vec![
        layout.sequence(&nodes[..=then]),
        Doc::Indent(Box::new(Doc::Concat(vec![Doc::Hard, action]))),
    ]))
}

fn action(layout: &Layout, nodes: &[Node]) -> Option<Doc> {
    let is = |node: &Node, word: &str| layout.atom(node).is_some_and(|atom| atom.is(word));
    let verb = nodes
        .iter()
        .position(|node| !layout.atom(node).is_some_and(Atom::is_comment))?;
    let first = &nodes[verb];
    if is(first, "update") {
        let set = nodes.iter().position(|node| is(node, "set"))?;
        return Some(layout.list(&nodes[..=set], &nodes[set + 1..]));
    }
    if is(first, "insert") {
        let values = nodes
            .iter()
            .position(|node| is(node, "values"))
            .unwrap_or(nodes.len());
        let mut parts = vec![layout.sequence(&nodes[..values])];
        if values < nodes.len() {
            parts.push(Doc::Hard);
            parts.push(layout.sequence(&nodes[values..]));
        }
        return Some(Doc::Concat(parts));
    }
    (is(first, "delete") || is(first, "do")).then(|| layout.sequence(nodes))
}
