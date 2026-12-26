//! Which words are certainly keywords, and so may be written in upper case. A word that could be
//! a name stays as typed: MySQL compares table names and aliases by case.

use super::atom::{Atom, may_precede_end};
use crate::token::{Dialect, TokenKind};

/// Words MySQL, Postgres and SQLite all refuse, in practice, as a bare name. Sorted.
#[rustfmt::skip]
const ALWAYS: [&str; 47] = [
    "all", "and", "as", "asc", "between", "by", "case", "check", "collate", "constraint",
    "create", "cross", "default", "desc", "distinct", "else", "except", "exists", "false",
    "for", "foreign", "from", "group", "having", "in", "inner", "intersect", "into", "is",
    "join", "lateral", "like", "limit", "natural", "not", "null", "on", "or", "order", "outer",
    "primary", "references", "select", "table", "then", "true", "union",
];
#[rustfmt::skip]
const ALSO_ALWAYS: [&str; 7] = ["unique", "using", "values", "when", "where", "window", "with"];
const STATEMENT_VERBS: [&str; 19] = [
    "alter",
    "analyze",
    "begin",
    "commit",
    "delete",
    "drop",
    "explain",
    "grant",
    "insert",
    "pragma",
    "release",
    "replace",
    "revoke",
    "rollback",
    "savepoint",
    "set",
    "show",
    "truncate",
    "update",
];
const DDL_WORDS: [&str; 9] = [
    "add",
    "column",
    "index",
    "materialized",
    "temp",
    "temporary",
    "unlogged",
    "view",
    "rename",
];

/// One flag an atom: whether to write it in upper case.
pub(super) fn keywords(atoms: &[Atom], dialect: Dialect) -> Vec<bool> {
    let significant: Vec<usize> = (0..atoms.len())
        .filter(|&index| !atoms[index].is_comment())
        .collect();
    let mut upper = vec![false; atoms.len()];
    let mut context = Context {
        atoms,
        significant: &significant,
        dialect,
        open_cases: 0,
    };
    for position in 0..significant.len() {
        upper[significant[position]] = context.is_keyword(position);
    }
    upper
}

struct Context<'a, 'b> {
    atoms: &'b [Atom<'a>],
    significant: &'b [usize],
    dialect: Dialect,
    open_cases: usize,
}

impl<'a, 'b> Context<'a, 'b> {
    fn at(&self, position: usize) -> Option<&'b Atom<'a>> {
        let atoms = self.atoms;
        self.significant.get(position).map(|&index| &atoms[index])
    }

    fn is_keyword(&mut self, position: usize) -> bool {
        let Some(&atom) = self.at(position) else {
            return false;
        };
        if atom.kind != TokenKind::Word || self.is_name(position) {
            return false;
        }
        let previous = position.checked_sub(1).and_then(|before| self.at(before));
        let next = self.at(position + 1);
        let called = next.is_some_and(|next| next.text == "(" && !next.space_before);
        if atom.is("case") {
            self.open_cases += 1;
        }
        if atom.is("end") && self.open_cases > 0 && previous.is_some_and(may_precede_end) {
            self.open_cases -= 1;
            return true;
        }
        let lower = atom.text.to_ascii_lowercase();
        if ALWAYS.binary_search(&lower.as_str()).is_ok() || ALSO_ALWAYS.contains(&lower.as_str()) {
            return true;
        }
        // @NOTE: `left(...)`, `if(...)` and `replace(...)` are functions.
        if called && atom.is_any(&["left", "right", "if", "replace", "set"]) {
            return false;
        }
        self.is_keyword_here(&atom, previous, next)
    }

    fn is_name(&self, position: usize) -> bool {
        let is_dot = |atom: Option<&Atom>| atom.is_some_and(|atom| atom.text == ".");
        let previous = position.checked_sub(1).and_then(|before| self.at(before));
        is_dot(previous)
            || is_dot(self.at(position + 1))
            || previous.is_some_and(|previous| previous.is("as"))
                && !self
                    .at(position)
                    .is_some_and(|atom| atom.is_any(&["select", "with", "values"]))
    }

    fn is_keyword_here(&self, atom: &Atom, previous: Option<&Atom>, next: Option<&Atom>) -> bool {
        let after = |words: &[&str]| previous.is_some_and(|previous| previous.is_any(words));
        let before = |words: &[&str]| next.is_some_and(|next| next.is_any(words));
        if previous.is_none_or(|previous| previous.text == ";" || previous.text == "(")
            && atom.is_any(&STATEMENT_VERBS)
        {
            return true;
        }
        if after(&["from", "join", "into", "table"]) && !atom.is("if") {
            return false;
        }
        let head = self.at(0);
        let is_ddl = head.is_some_and(|head| head.is_any(&["create", "alter", "drop"]));
        let grants = head.is_some_and(|head| head.is_any(&["grant", "revoke"]));
        let listed = previous.is_some_and(|previous| previous.text == ",");
        if grants && (listed && atom.is_any(&STATEMENT_VERBS) || atom.is("to")) {
            return true;
        }
        if listed && is_ddl && atom.is_any(&STATEMENT_VERBS) {
            return true;
        }
        let closed = previous.is_some_and(|previous| previous.text == ")");
        match atom.text.to_ascii_lowercase().as_str() {
            "left" | "right" | "full" => before(&["join", "outer"]),
            "ilike" => self.dialect == Dialect::Postgres,
            "offset" => next.is_some_and(is_amount),
            "returning" => !after(&["select", "where", "and", "or", "by", "set"]),
            "set" => self.follows_update_target() || after(&["update", "delete", "character"]),
            "update" => closed || after(&["on", "for", "do", "key"]),
            "delete" | "insert" => closed || after(&["on", "for", "do", "then"]),
            "skip" => before(&["locked"]),
            "locked" => after(&["skip"]),
            "nowait" => after(&["update", "share"]),
            "ignore" => after(&["insert"]),
            "escape" => next.is_some_and(|next| next.kind == TokenKind::String),
            "conflict" => after(&["on"]),
            "do" => before(&["update", "nothing"]),
            "nothing" => after(&["do"]),
            "duplicate" => after(&["on"]) && before(&["key"]),
            "key" => after(&["primary", "foreign", "duplicate", "unique"]),
            "over" => previous.is_some_and(|previous| previous.text == ")"),
            "partition" => before(&["by"]),
            "filter" => previous.is_some_and(|previous| previous.text == ")"),
            "recursive" => after(&["with"]),
            "nulls" => before(&["first", "last"]),
            "first" | "last" => after(&["nulls"]),
            "rows" | "range" => before(&["between", "unbounded", "current"]),
            "unbounded" => before(&["preceding", "following"]),
            "preceding" | "following" => previous.is_some_and(|previous| {
                previous.is("unbounded") || previous.kind == TokenKind::Number
            }),
            "current" => before(&["row"]),
            "row" => after(&["current", "each"]),
            "explain" | "analyze" => after(&["explain"]),
            "if" => is_ddl && before(&["not", "exists"]),
            "cascade" | "restrict" => after(&["delete", "update"]) || is_ddl,
            "replace" => after(&["or"]),
            word => is_ddl && DDL_WORDS.contains(&word),
        }
    }

    fn follows_update_target(&self) -> bool {
        self.at(0)
            .is_some_and(|head| head.is_any(&["update", "insert", "with", "replace"]))
    }
}

fn is_amount(atom: &Atom) -> bool {
    matches!(atom.kind, TokenKind::Number | TokenKind::Parameter(_))
}
