//! Walks the clauses of one query or data change, collecting its relations and noting what
//! the cursor's position expects.

use super::table::Functions;
use super::tree::{Group, Node};
use super::walk::is_query;
use super::{Cte, Name, Place, Relation};

/// Which relations the cursor's position can see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Visible {
    Block,
    /// Only the table being written to.
    Target,
    Nothing,
}

pub(super) struct CursorAt<'t, 'a> {
    pub(super) place: Place,
    pub(super) visible: Visible,
    /// The query below that holds the cursor, when it is not in this one.
    pub(super) subquery: Option<&'t [Node<'a>]>,
    /// In `ON CONFLICT`, where `excluded` exists.
    pub(super) excluded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clause {
    Start,
    Expression,
    /// After a table: a keyword, an alias or another table.
    AfterTable,
    /// The left side of `SET`.
    SetTarget,
    NewName,
    Unknown,
}

/// Where the walk stands between two nodes.
#[derive(Debug, Clone, Copy)]
struct State {
    clause: Clause,
    /// A whole operand came last, so only a keyword or an alias can follow.
    complete: bool,
    /// The next name is a new one: an alias, or a type.
    naming: bool,
    in_set: bool,
}

impl State {
    fn enter(&mut self, clause: Clause) {
        self.clause = clause;
        self.complete = false;
        self.naming = false;
    }
}

/// Words inside an expression after which an operand is expected.
const OPERATOR_WORDS: [&str; 27] = [
    "all", "and", "any", "between", "by", "case", "distinct", "div", "else", "escape", "exists",
    "ilike", "in", "interval", "is", "like", "mod", "not", "or", "regexp", "rlike", "similar",
    "some", "then", "to", "when", "xor",
];

pub(super) struct Block<'t, 'a, 'c> {
    pub(super) ctes: &'c mut Vec<Cte>,
    pub(super) relations: Vec<Relation>,
    pub(super) target: Option<Relation>,
    /// The columns already named by the list the cursor is in.
    pub(super) listed: Vec<Name>,
    pub(super) cursor: Option<CursorAt<'t, 'a>>,
    set_targets: Vec<Name>,
    /// What an expression sees; `VALUES` of an `INSERT` sees nothing.
    visible: Visible,
    in_conflict: bool,
}

impl<'t, 'a, 'c> Block<'t, 'a, 'c> {
    pub(super) fn new(ctes: &'c mut Vec<Cte>) -> Self {
        Self {
            ctes,
            relations: Vec::new(),
            target: None,
            listed: Vec::new(),
            cursor: None,
            set_targets: Vec::new(),
            visible: Visible::Block,
            in_conflict: false,
        }
    }

    pub(super) fn read(nodes: &'t [Node<'a>], ctes: &'c mut Vec<Cte>) -> Self {
        let mut block = Self::new(ctes);
        block.statement(nodes);
        block.finish_listed();
        block
    }

    pub(super) fn found(&mut self, place: Place, visible: Visible) {
        if self.cursor.is_some() {
            return;
        }
        self.cursor = Some(CursorAt {
            place,
            visible,
            subquery: None,
            excluded: self.in_conflict,
        });
    }

    /// The cursor is in a query below this one.
    pub(super) fn enter(&mut self, query: &'t [Node<'a>], visible: Visible) {
        if self.cursor.is_some() {
            return;
        }
        self.cursor = Some(CursorAt {
            place: Place::Unknown,
            visible,
            subquery: Some(query),
            excluded: false,
        });
    }

    fn statement(&mut self, nodes: &'t [Node<'a>]) {
        let Some(head) = nodes.first() else {
            return;
        };
        if let Node::Group(group) = head {
            if group.holds_cursor {
                self.enter(&group.nodes, Visible::Block);
            }
            return;
        }
        if head.is_one_of(&["explain", "describe", "desc"]) {
            return self.statement(explained(nodes));
        }
        if head.is_one_of(&["insert", "replace"]) {
            return self.insert(nodes);
        }
        if head.is_word("create") {
            return self.create(nodes);
        }
        if head.is_one_of(&["select", "update", "delete", "truncate", "drop", "alter"]) {
            return self.clauses(nodes, 0, Clause::Start);
        }
        // @NOTE: the `select` of a grant is a privilege, not a query.
        if head.is_one_of(&["grant", "revoke"]) {
            if nodes.iter().any(Node::holds_cursor) {
                self.found(Place::Unknown, Visible::Block);
            }
            return;
        }
        self.unknown(nodes);
    }

    /// A statement of another kind may still end in a query.
    fn unknown(&mut self, nodes: &'t [Node<'a>]) {
        let query = nodes
            .iter()
            .position(|node| node.is_one_of(&["select", "with"]));
        match query.map(|start| &nodes[start..]) {
            Some(query) if query.iter().any(Node::holds_cursor) => {
                self.enter(query, Visible::Nothing);
            }
            _ if nodes.iter().any(Node::holds_cursor) => {
                self.found(Place::Unknown, Visible::Block);
            }
            _ => {}
        }
    }

    fn create(&mut self, nodes: &'t [Node<'a>]) {
        let named = nodes.iter().skip(1).find(|node| {
            !node.is_one_of(&[
                "or",
                "replace",
                "temp",
                "temporary",
                "unlogged",
                "table",
                "view",
                "materialized",
                "if",
                "not",
                "exists",
            ])
        });
        if matches!(named, Some(Node::Cursor)) {
            return self.found(Place::NewName, Visible::Block);
        }
        self.unknown(nodes);
    }

    fn insert(&mut self, nodes: &'t [Node<'a>]) {
        let skipped = nodes
            .iter()
            .skip(1)
            .take_while(|node| {
                node.is_one_of(&[
                    "or",
                    "replace",
                    "ignore",
                    "low_priority",
                    "high_priority",
                    "delayed",
                    "rollback",
                    "abort",
                    "fail",
                    "into",
                ])
            })
            .count();
        let mut index = self.table(nodes, 1 + skipped, Functions::No);
        self.target = self.relations.first().cloned();
        self.visible = Visible::Target;
        if let Some(Node::Group(list)) = nodes.get(index)
            && !is_query(list)
        {
            self.column_list(list, Visible::Target);
            index += 1;
        }
        let rest = nodes.get(index..).unwrap_or_default();
        if starts_query(rest) {
            let end = query_end(rest);
            let query = &rest[..end];
            if query.iter().any(Node::holds_cursor) {
                self.enter(query, Visible::Nothing);
            }
            index += end;
        }
        self.clauses(nodes, index, Clause::AfterTable);
    }

    /// Joins in parentheses, read like the list after `FROM`.
    pub(super) fn joined(&mut self, nodes: &'t [Node<'a>]) {
        let index = self.table(nodes, 0, Functions::Allowed);
        self.clauses(nodes, index, Clause::AfterTable);
    }

    fn clauses(&mut self, nodes: &'t [Node<'a>], mut index: usize, clause: Clause) {
        let mut state = State {
            clause,
            complete: false,
            naming: false,
            in_set: false,
        };
        while let Some(node) = nodes.get(index) {
            let after_dot = index > 0 && matches!(nodes[index - 1], Node::Dot);
            index = match node.word() {
                Some(_) if !after_dot => self.word(nodes, index, &mut state),
                _ => self.other(nodes, index, &mut state),
            };
        }
    }

    /// Handles a word and returns where the walk goes on.
    fn word(&mut self, nodes: &'t [Node<'a>], index: usize, state: &mut State) -> usize {
        let node = &nodes[index];
        let previous = index.checked_sub(1).and_then(|before| nodes.get(before));
        let lower = node.word().unwrap_or_default().to_ascii_lowercase();
        match lower.as_str() {
            "from" if previous.is_some_and(|node| node.is_word("distinct")) => {
                state.complete = false;
            }
            "from" | "join" | "straight_join" => {
                state.enter(Clause::AfterTable);
                return self.table(nodes, index + 1, Functions::Allowed);
            }
            "using" => return self.using(nodes, index, state),
            "on" => return self.on(nodes, index, state),
            "select" | "where" | "having" | "returning" => {
                self.leave_values();
                state.in_set = false;
                state.enter(Clause::Expression);
            }
            "set" => {
                state.in_set = true;
                state.enter(Clause::SetTarget);
            }
            "values" | "value" => {
                if self.target.is_some() {
                    self.visible = Visible::Nothing;
                }
                state.enter(Clause::Expression);
            }
            "by" => state.enter(Clause::Expression),
            "group" | "order" | "limit" | "offset" | "window" | "for" | "fetch" | "into" | "do"
            | "delete" => {
                state.in_set = false;
                state.enter(Clause::NewName);
            }
            "update" if index == 0 => {
                let end = self.table(nodes, index + 1, Functions::No);
                self.target = self.relations.first().cloned();
                state.enter(Clause::AfterTable);
                return end;
            }
            "truncate" | "drop" | "alter" if index == 0 => {
                return self.definition(nodes, state);
            }
            "as" => state.naming = true,
            word if OPERATOR_WORDS.contains(&word) => state.complete = false,
            _ => return self.other(nodes, index, state),
        }
        index + 1
    }

    fn using(&mut self, nodes: &'t [Node<'a>], index: usize, state: &mut State) -> usize {
        state.enter(Clause::AfterTable);
        match nodes.get(index + 1) {
            Some(Node::Group(list)) if !is_query(list) => {
                self.column_list(list, Visible::Block);
                index + 2
            }
            _ => self.table(nodes, index + 1, Functions::Allowed),
        }
    }

    fn on(&mut self, nodes: &'t [Node<'a>], index: usize, state: &mut State) -> usize {
        let next = nodes.get(index + 1);
        if next.is_some_and(|node| node.is_word("duplicate")) {
            self.leave_values();
            state.in_set = true;
            state.enter(Clause::SetTarget);
            // @NOTE: past `DUPLICATE KEY UPDATE`.
            return index + 4;
        }
        if !next.is_some_and(|node| node.is_word("conflict")) {
            state.enter(Clause::Expression);
            return index + 1;
        }
        self.leave_values();
        self.in_conflict = true;
        state.enter(Clause::NewName);
        match nodes.get(index + 2) {
            Some(Node::Group(list)) => {
                self.column_list(list, Visible::Target);
                index + 3
            }
            _ => index + 2,
        }
    }

    fn leave_values(&mut self) {
        if self.target.is_some() && self.visible == Visible::Nothing {
            self.visible = Visible::Target;
        }
    }

    /// `TRUNCATE`, `DROP` and `ALTER`: only those of tables and views are known.
    fn definition(&mut self, nodes: &'t [Node<'a>], state: &mut State) -> usize {
        let mut index = 1;
        let truncates = nodes[0].is_word("truncate");
        let names_tables = nodes
            .get(index)
            .is_some_and(|node| node.is_one_of(&["table", "view", "materialized"]));
        if !truncates && !names_tables {
            state.enter(Clause::Unknown);
            return index;
        }
        while nodes
            .get(index)
            .is_some_and(|node| node.is_one_of(&["table", "view", "materialized"]))
        {
            index += 1;
        }
        let end = self.table(nodes, index, Functions::No);
        if nodes[0].is_word("alter") {
            self.target = self.relations.first().cloned();
            state.enter(Clause::Unknown);
        } else {
            state.enter(Clause::AfterTable);
        }
        end
    }

    fn other(&mut self, nodes: &'t [Node<'a>], index: usize, state: &mut State) -> usize {
        match &nodes[index] {
            Node::Cursor => self.cursor_in(state),
            Node::Comma => return self.comma(nodes, index, state),
            Node::Dot => state.complete = false,
            Node::Operator(operator) => self.operator(operator, state),
            Node::Group(group) => self.group(group, state),
            node => {
                if state.clause == Clause::SetTarget
                    && let Some(name) = node.name()
                {
                    self.set_targets.push(name);
                }
                state.complete = true;
                state.naming = false;
            }
        }
        index + 1
    }

    fn cursor_in(&mut self, state: &mut State) {
        let busy = state.complete || state.naming;
        let (place, visible) = match state.clause {
            Clause::Expression if busy => (Place::NewName, self.visible),
            Clause::Expression => (Place::Column, self.visible),
            Clause::SetTarget if busy => (Place::NewName, Visible::Target),
            Clause::SetTarget => (Place::TargetColumn, Visible::Target),
            Clause::AfterTable | Clause::NewName => (Place::NewName, self.visible),
            Clause::Start | Clause::Unknown => (Place::Unknown, self.visible),
        };
        self.found(place, visible);
        state.complete = true;
    }

    fn comma(&mut self, nodes: &'t [Node<'a>], index: usize, state: &mut State) -> usize {
        state.complete = false;
        state.naming = false;
        match state.clause {
            Clause::AfterTable => return self.table(nodes, index + 1, Functions::Allowed),
            Clause::Expression if state.in_set => state.clause = Clause::SetTarget,
            _ => {}
        }
        index + 1
    }

    fn operator(&mut self, operator: &str, state: &mut State) {
        match operator {
            "=" if state.clause == Clause::SetTarget => state.enter(Clause::Expression),
            "::" => state.naming = true,
            // @NOTE: `select *` against `a * b`.
            "*" => state.complete = !state.complete,
            _ => state.complete = false,
        }
    }

    fn group(&mut self, group: &'t Group<'a>, state: &mut State) {
        if state.clause == Clause::SetTarget && !is_query(group) {
            self.column_list(group, Visible::Target);
        } else if is_query(group) {
            if group.holds_cursor {
                self.enter(&group.nodes, self.visible);
            }
        } else {
            self.expression_group(group);
        }
        state.complete = true;
        state.naming = false;
    }

    /// Parentheses inside an expression, where `FROM` or `ORDER` are no clauses.
    pub(super) fn expression_group(&mut self, group: &'t Group<'a>) {
        if !group.holds_cursor {
            return;
        }
        if is_query(group) {
            return self.enter(&group.nodes, self.visible);
        }
        let mut state = State {
            clause: Clause::Expression,
            complete: false,
            naming: false,
            in_set: false,
        };
        for node in &group.nodes {
            match node {
                Node::Word(_) if node.is_one_of(&OPERATOR_WORDS) => state.complete = false,
                Node::Word(_) if node.is_one_of(&["from", "for", "where", "order"]) => {
                    state.complete = false;
                }
                Node::Word(_) if node.is_word("as") => state.naming = true,
                Node::Cursor => self.cursor_in(&mut state),
                Node::Comma => state.enter(Clause::Expression),
                Node::Dot => state.complete = false,
                Node::Operator(operator) => self.operator(operator, &mut state),
                Node::Group(inner) => {
                    self.expression_group(inner);
                    state.complete = true;
                }
                _ => state.complete = true,
            }
        }
    }

    /// The column list of an `INSERT`, `ON CONFLICT`, `USING` or `SET (a, b)`.
    fn column_list(&mut self, list: &'t Group<'a>, visible: Visible) {
        let mut names = Vec::new();
        let mut expects_name = true;
        for node in &list.nodes {
            match node {
                Node::Cursor if expects_name => self.found(Place::TargetColumn, visible),
                Node::Cursor => self.found(Place::NewName, visible),
                Node::Group(inner) => self.expression_group(inner),
                node => names.extend(node.name()),
            }
            expects_name = matches!(node, Node::Comma);
        }
        if list.holds_cursor {
            self.listed = names;
        }
    }

    /// Runs after the walk: the `SET` list is only whole then.
    fn finish_listed(&mut self) {
        let in_set_list = self.listed.is_empty()
            && self
                .cursor
                .as_ref()
                .is_some_and(|cursor| cursor.place == Place::TargetColumn);
        if in_set_list {
            self.listed = std::mem::take(&mut self.set_targets);
        }
    }
}

/// What an `EXPLAIN` explains.
fn explained<'t, 'a>(nodes: &'t [Node<'a>]) -> &'t [Node<'a>] {
    let statement = nodes.iter().position(|node| {
        node.is_one_of(&["select", "insert", "update", "delete", "replace", "with"])
    });
    match statement {
        Some(start) => &nodes[start..],
        None => &[],
    }
}

fn starts_query(nodes: &[Node]) -> bool {
    match nodes.first() {
        Some(Node::Group(group)) => is_query(group),
        Some(node) => node.is_one_of(&["select", "with"]),
        None => false,
    }
}

/// Where the query of an `INSERT` ends.
fn query_end(nodes: &[Node]) -> usize {
    let ends = |index: usize| {
        let next = nodes.get(index + 1);
        let upsert = nodes[index].is_word("on")
            && next.is_some_and(|node| node.is_one_of(&["conflict", "duplicate"]));
        upsert || nodes[index].is_word("returning")
    };
    (0..nodes.len())
        .find(|&index| ends(index))
        .unwrap_or(nodes.len())
}
