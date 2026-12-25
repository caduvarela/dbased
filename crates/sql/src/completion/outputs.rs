//! The column names a subquery or a `WITH` entry gives.

use super::clause::Block;
use super::tree::{Node, is_one_of};
use super::walk::{read_with, segments};
use super::{Cte, Output, Source};

/// Past this nesting `*` stops being followed, so names that read each other many times over
/// cannot grow without bound.
const MAX_STAR_DEPTH: usize = 6;

/// Words that end a select list.
const AFTER_A_SELECT_LIST: [&str; 8] = [
    "from", "where", "group", "order", "having", "limit", "into", "window",
];

/// Words that end an expression without naming it.
const NEVER_AN_ALIAS: [&str; 12] = [
    "and",
    "current_date",
    "current_time",
    "current_timestamp",
    "current_user",
    "end",
    "false",
    "is",
    "not",
    "null",
    "or",
    "true",
];

pub(super) fn query_outputs(nodes: &[Node], ctes: &mut Vec<Cte>) -> Vec<Output> {
    let base = ctes.len();
    let with = read_with(nodes, ctes);
    let rest = nodes.get(with.end..).unwrap_or_default();
    // @NOTE: the first branch of a `UNION` names the columns.
    let outputs = match segments(rest).first() {
        Some(segment) => match segment.nodes.first() {
            Some(Node::Group(group)) => query_outputs(&group.nodes, ctes),
            _ => select_outputs(segment.nodes, ctes),
        },
        None => Vec::new(),
    };
    ctes.truncate(base);
    outputs
}

fn select_outputs(nodes: &[Node], ctes: &mut Vec<Cte>) -> Vec<Output> {
    if !nodes.first().is_some_and(|node| node.is_word("select")) {
        return Vec::new();
    }
    let mut list = &nodes[1..];
    while list
        .first()
        .is_some_and(|node| node.is_one_of(&["distinct", "all", "on"]))
    {
        let skips_group = list[0].is_word("on") && matches!(list.get(1), Some(Node::Group(_)));
        list = &list[1 + usize::from(skips_group)..];
    }
    let end = (0..list.len())
        .find(|&index| {
            let is_distinct_from = index > 0 && list[index - 1].is_word("distinct");
            list[index].is_one_of(&AFTER_A_SELECT_LIST) && !is_distinct_from
        })
        .unwrap_or(list.len());
    let mut outputs: Vec<Output> = list[..end]
        .split(|node| matches!(node, Node::Comma))
        .filter_map(output)
        .collect();
    if outputs
        .iter()
        .any(|output| matches!(output, Output::AllOf(_)))
    {
        outputs.push(Output::Relations(Block::read(nodes, ctes).relations));
    }
    outputs
}

fn output(item: &[Node]) -> Option<Output> {
    let (last, rest) = item.split_last()?;
    if matches!(last, Node::Operator("*")) {
        return match rest {
            [] => Some(Output::AllOf(None)),
            [.., table, Node::Dot] => table.name().map(|name| Output::AllOf(Some(name))),
            _ => None,
        };
    }
    let name = last.name()?;
    let keyword = last
        .word()
        .is_some_and(|word| is_one_of(word, &NEVER_AN_ALIAS));
    let names_it = match rest.last() {
        None => !keyword,
        Some(previous) if previous.is_word("as") => true,
        Some(Node::Dot) => true,
        Some(Node::Operator(_) | Node::Comma) => false,
        Some(_) => !keyword,
    };
    names_it.then_some(Output::Column(name))
}

/// The names of `x (a, b)`.
pub(super) fn with_list_columns(nodes: &[Node]) -> Vec<Output> {
    nodes
        .iter()
        .filter_map(Node::name)
        .map(Output::Column)
        .collect()
}

pub(super) fn capped(outputs: Vec<Output>) -> Vec<Output> {
    if star_depth(&outputs) <= MAX_STAR_DEPTH {
        return outputs;
    }
    outputs
        .into_iter()
        .filter(|output| !matches!(output, Output::Relations(_)))
        .collect()
}

fn star_depth(outputs: &[Output]) -> usize {
    let below = outputs.iter().filter_map(|output| match output {
        Output::Relations(relations) => relations
            .iter()
            .filter_map(|relation| match &relation.source {
                Source::Query(inner) => Some(star_depth(inner)),
                Source::Table { .. } => None,
            })
            .max(),
        _ => None,
    });
    below.max().map_or(0, |depth| depth + 1)
}
