//! A table named in `FROM`, `JOIN`, `UPDATE` and the like, with its alias.

use super::clause::{Block, Visible};
use super::outputs::{capped, query_outputs, with_list_columns};
use super::tree::{Group, Node, is_one_of};
use super::walk::is_query;
use super::{Name, Output, Place, Relation, Source};

impl Name {
    fn matches(&self, other: &Name) -> bool {
        if self.quoted || other.quoted {
            return self.text == other.text;
        }
        self.text.eq_ignore_ascii_case(&other.text)
    }
}

/// Words that follow a table and so are never its name or its alias.
const AFTER_A_TABLE: [&str; 45] = [
    "add",
    "alter",
    "change",
    "drop",
    "modify",
    "rename",
    "as",
    "cross",
    "default",
    "do",
    "except",
    "fetch",
    "for",
    "force",
    "from",
    "full",
    "group",
    "having",
    "ignore",
    "inner",
    "intersect",
    "into",
    "join",
    "left",
    "limit",
    "natural",
    "offset",
    "on",
    "order",
    "outer",
    "partition",
    "returning",
    "right",
    "select",
    "set",
    "straight_join",
    "tablesample",
    "union",
    "use",
    "using",
    "values",
    "when",
    "where",
    "window",
    "with",
];

/// Words that may stand between the keyword and the table.
const BEFORE_A_TABLE: [&str; 7] = [
    "only",
    "lateral",
    "ignore",
    "low_priority",
    "quick",
    "if",
    "exists",
];

/// Whether a name followed by parentheses is a table function.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Functions {
    Allowed,
    /// The parentheses after a target hold its column list.
    No,
}

impl<'t, 'a> Block<'t, 'a, '_> {
    /// Reads one table reference at `index` and returns where it ends. The word being typed
    /// is not a relation.
    pub(super) fn table(
        &mut self,
        nodes: &'t [Node<'a>],
        mut index: usize,
        functions: Functions,
    ) -> usize {
        while nodes
            .get(index)
            .is_some_and(|node| node.is_one_of(&BEFORE_A_TABLE))
        {
            index += 1;
        }
        match nodes.get(index) {
            Some(Node::Cursor) => {
                self.found(Place::Table, Visible::Block);
                self.alias(nodes, index + 1).0
            }
            Some(Node::Group(group)) => self.grouped_table(group, nodes, index + 1),
            Some(node) if is_name(node) => self.named_table(nodes, index, functions),
            _ => index,
        }
    }

    fn named_table(
        &mut self,
        nodes: &'t [Node<'a>],
        mut index: usize,
        functions: Functions,
    ) -> usize {
        let Some(mut name) = nodes.get(index).and_then(Node::name) else {
            return index;
        };
        let mut schema = None;
        index += 1;
        while matches!(nodes.get(index), Some(Node::Dot)) {
            let Some(next) = nodes.get(index + 1).and_then(Node::name) else {
                break;
            };
            schema = Some(std::mem::replace(&mut name, next));
            index += 2;
        }
        let mut is_function = false;
        if functions == Functions::Allowed
            && let Some(Node::Group(arguments)) = nodes.get(index)
        {
            self.expression_group(arguments);
            is_function = true;
            index += 1;
        }
        let (index, alias, columns) = self.alias(nodes, index);
        let cte = self
            .ctes
            .iter()
            .rev()
            .find(|cte| schema.is_none() && cte.name.matches(&name));
        let relation = if is_function {
            Relation {
                alias: alias.or(Some(name)),
                source: Source::Query(columns.unwrap_or_default()),
            }
        } else if let Some(cte) = cte {
            Relation {
                alias: alias.or(Some(name)),
                source: Source::Query(columns.unwrap_or_else(|| cte.outputs.clone())),
            }
        } else {
            Relation {
                alias,
                source: Source::Table { schema, name },
            }
        };
        self.relations.push(relation);
        index
    }

    /// A subquery, or joins in parentheses.
    fn grouped_table(
        &mut self,
        group: &'t Group<'a>,
        nodes: &'t [Node<'a>],
        index: usize,
    ) -> usize {
        if !is_query(group) {
            self.joined(&group.nodes);
            return self.alias(nodes, index).0;
        }
        if group.holds_cursor {
            self.enter(&group.nodes, Visible::Block);
        }
        let (index, alias, columns) = self.alias(nodes, index);
        let outputs = columns.unwrap_or_else(|| capped(query_outputs(&group.nodes, self.ctes)));
        self.relations.push(Relation {
            alias,
            source: Source::Query(outputs),
        });
        index
    }

    /// `[AS] alias [(columns)]`: where it ends, the alias and the column list.
    fn alias(
        &mut self,
        nodes: &'t [Node<'a>],
        mut index: usize,
    ) -> (usize, Option<Name>, Option<Vec<Output>>) {
        let has_as = nodes.get(index).is_some_and(|node| node.is_word("as"));
        index += usize::from(has_as);
        match nodes.get(index) {
            Some(Node::Cursor) => {
                self.found(Place::NewName, Visible::Block);
                (index + 1, None, None)
            }
            Some(node) if is_name(node) => {
                let alias = node.name();
                index += 1;
                let mut columns = None;
                // @NOTE: only after `AS` or a subquery is this a column list and not the
                // columns of an `INSERT`.
                if let Some(Node::Group(list)) = nodes.get(index)
                    && !list.holds_cursor
                    && !is_query(list)
                    && !has_as
                {
                    columns = Some(with_list_columns(&list.nodes));
                    index += 1;
                }
                (index, alias, columns)
            }
            _ => (index, None, None),
        }
    }
}

fn is_name(node: &Node) -> bool {
    match node {
        Node::Quoted(_) => true,
        Node::Word(word) => !is_one_of(word, &AFTER_A_TABLE),
        _ => false,
    }
}

/// Every table named anywhere, for a statement the finder does not know.
pub(super) fn all_relations(nodes: &[Node]) -> Vec<Relation> {
    let mut ctes = Vec::new();
    let mut block = Block::new(&mut ctes);
    collect_relations(&mut block, nodes);
    block.relations
}

fn collect_relations<'t, 'a>(block: &mut Block<'t, 'a, '_>, nodes: &'t [Node<'a>]) {
    for (index, node) in nodes.iter().enumerate() {
        if let Node::Group(group) = node {
            collect_relations(block, &group.nodes);
        }
        if node.is_one_of(&["from", "join", "into", "update", "table", "on"]) {
            block.table(nodes, index + 1, Functions::No);
        }
    }
}
