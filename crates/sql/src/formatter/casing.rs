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
const STATEMENT_VERBS: [&str; 20] = [
    "alter",
    "analyze",
    "begin",
    "commit",
    "delete",
    "drop",
    "explain",
    "grant",
    "insert",
    "merge",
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
/// Words of a `CREATE` that name no column there unless they start a definition.
const DDL_WORDS: [&str; 21] = [
    "always",
    "auto_increment",
    "autoincrement",
    "concurrently",
    "deferrable",
    "deferred",
    "generated",
    "global",
    "identity",
    "index",
    "initially",
    "local",
    "materialized",
    "stored",
    "temp",
    "temporary",
    "unlogged",
    "unsigned",
    "view",
    "virtual",
    "zerofill",
];
/// MySQL table options, written `name = value`.
const TABLE_OPTIONS: [&str; 6] = [
    "auto_increment",
    "charset",
    "collate",
    "comment",
    "engine",
    "row_format",
];
/// What may stand before the query an `EXPLAIN` explains.
pub(super) const EXPLAIN_WORDS: [&str; 6] =
    ["analyse", "analyze", "explain", "plan", "query", "verbose"];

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

/// Takes back the flag of a word that may as well be the name of what a `CREATE` makes or works
/// on. MySQL compares such names by case, so lowering one could rename it.
pub(super) fn keep_possible_names(atoms: &[Atom], keywords: &mut [bool]) {
    let mut words = (0..atoms.len()).filter(|&index| !atoms[index].is_comment());
    let Some(head) = words.next() else {
        return;
    };
    if !atoms[head].is("create") {
        return;
    }
    let mut previous = head;
    for index in words {
        let named = atoms[previous].is_any(&["view", "exists", "on", "index"]);
        if named && atoms[index].is_any(&DDL_WORDS) && !atoms[index].is("concurrently") {
            keywords[index] = false;
        }
        previous = index;
    }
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
        if atom.kind != TokenKind::Word || self.is_name(position) && !self.is_identity(position) {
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
        self.is_keyword_here(position, &atom, previous, next)
    }

    /// `GENERATED ALWAYS AS IDENTITY` names nothing.
    fn is_identity(&self, position: usize) -> bool {
        self.at(0).is_some_and(|head| head.is("create"))
            && self.at(position).is_some_and(|atom| atom.is("identity"))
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

    fn is_keyword_here(
        &self,
        position: usize,
        atom: &Atom,
        previous: Option<&Atom>,
        next: Option<&Atom>,
    ) -> bool {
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
        let starts_item = previous.is_some_and(|previous| matches!(previous.text, "(" | ","));
        if head.is_some_and(|head| head.is("explain")) && atom.is_any(&EXPLAIN_WORDS) {
            return true;
        }
        if head.is_some_and(|head| head.is("merge")) && is_merge_word(atom, previous) {
            return true;
        }
        if is_ddl && next.is_some_and(|next| next.text == "=") && atom.is_any(&TABLE_OPTIONS) {
            return true;
        }
        let indexes = is_ddl && starts_item && atom.is_any(&["index", "key"]);
        if indexes && self.at(position + 2).is_some_and(|after| after.text == "(") {
            return true;
        }
        if let Some(keyword) = is_query_word(atom, previous, next) {
            return keyword;
        }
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
            "over" => closed && next.is_some_and(names_a_window),
            "partition" => before(&["by"]),
            "filter" => closed && next.is_some_and(|next| next.text == "("),
            "recursive" => after(&["with"]),
            "nulls" => before(&["first", "last"]),
            "first" | "last" => after(&["nulls", "fetch"]),
            "rows" | "range" | "groups" => {
                let fetched = previous.is_some_and(is_amount) && before(&["only", "with"]);
                fetched || before(&["between", "unbounded", "current"])
            }
            "unbounded" => before(&["preceding", "following"]),
            "preceding" | "following" => previous.is_some_and(|previous| {
                previous.is("unbounded") || previous.kind == TokenKind::Number
            }),
            "current" => before(&["row"]),
            "row" => after(&["current", "each"]),
            "if" => is_ddl && before(&["not", "exists"]),
            "cascade" | "restrict" => after(&["delete", "update"]) || is_ddl,
            "replace" => after(&["or"]),
            "add" | "column" | "rename" => is_ddl,
            word => is_ddl && !starts_item && DDL_WORDS.contains(&word),
        }
    }

    fn follows_update_target(&self) -> bool {
        self.at(0)
            .is_some_and(|head| head.is_any(&["update", "insert", "with", "replace", "merge"]))
    }
}

fn is_merge_word(atom: &Atom, previous: Option<&Atom>) -> bool {
    let after = |words: &[&str]| previous.is_some_and(|previous| previous.is_any(words));
    match atom.text.to_ascii_lowercase().as_str() {
        "matched" => after(&["when", "not"]),
        "source" | "target" => after(&["by"]),
        "update" | "delete" | "insert" => after(&["then"]),
        "do" => after(&["then"]),
        "nothing" => after(&["do"]),
        _ => false,
    }
}

/// Words of grouping, windows and locking; `None` for any other word.
fn is_query_word(atom: &Atom, previous: Option<&Atom>, next: Option<&Atom>) -> Option<bool> {
    let after = |words: &[&str]| previous.is_some_and(|previous| previous.is_any(words));
    let before = |words: &[&str]| next.is_some_and(|next| next.is_any(words));
    let keyword = match atom.text.to_ascii_lowercase().as_str() {
        "within" => before(&["group"]),
        "grouping" => before(&["sets"]),
        "sets" => after(&["grouping"]),
        "rollup" | "cube" => after(&["by", "with"]),
        "exclude" => before(&["current", "group", "ties", "no"]),
        "ties" => after(&["exclude", "with"]),
        "others" => after(&["no"]),
        "of" => after(&["update", "share"]),
        "share" => after(&["for", "key", "in"]),
        "no" => after(&["for", "exclude"]) && before(&["key", "others"]),
        "key" if after(&["no", "for"]) => true,
        "fetch" => before(&["first", "next"]),
        "next" => after(&["fetch"]),
        "only" => after(&["rows", "row"]),
        _ => return None,
    };
    Some(keyword)
}

/// What may follow `OVER`; anything else makes it an alias written without `AS`.
fn names_a_window(next: &Atom) -> bool {
    let word = next.text.to_ascii_lowercase();
    let reserved = ALWAYS.binary_search(&word.as_str()).is_ok()
        || ALSO_ALWAYS.contains(&word.as_str())
        || next.is_any(&["offset", "returning", "left", "right", "full", "fetch"]);
    match next.kind {
        TokenKind::Word => !reserved,
        TokenKind::QuotedIdentifier => true,
        _ => next.text == "(",
    }
}

fn is_amount(atom: &Atom) -> bool {
    matches!(atom.kind, TokenKind::Number | TokenKind::Parameter(_))
}
