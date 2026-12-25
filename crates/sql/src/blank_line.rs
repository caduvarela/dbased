//! Decides whether a blank line may end a statement (docs/PROJECT.md 9.4.1). It is not a
//! grammar: it splits only when it recognises both sides, and keeps the text whole otherwise.

use crate::token::{Dialect, Token, TokenKind};

const COMMON_STARTS: [&str; 18] = [
    "select",
    "insert",
    "update",
    "delete",
    "with",
    "create",
    "drop",
    "alter",
    "truncate",
    "begin",
    "commit",
    "rollback",
    "savepoint",
    "release",
    "set",
    "explain",
    "grant",
    "revoke",
];
// @NOTE: words that may also continue a statement (`do`, `end`, `desc`, `lock`, `fetch`,
// `values`, `table`) are deliberately absent.
const POSTGRES_STARTS: [&str; 17] = [
    "show",
    "merge",
    "vacuum",
    "analyze",
    "call",
    "comment",
    "reset",
    "prepare",
    "declare",
    "copy",
    "start",
    "deallocate",
    "listen",
    "notify",
    "unlisten",
    "refresh",
    "reindex",
];
const MYSQL_STARTS: [&str; 10] = [
    "show",
    "replace",
    "use",
    "call",
    "describe",
    "analyze",
    "start",
    "prepare",
    "deallocate",
    "reset",
];
const SQLITE_STARTS: [&str; 7] = [
    "replace", "pragma", "vacuum", "analyze", "reindex", "attach", "detach",
];

/// Heads of statements that are complete unless their last word says otherwise.
const SIMPLE_HEADS: [&str; 18] = [
    "delete",
    "begin",
    "start",
    "commit",
    "rollback",
    "end",
    "savepoint",
    "release",
    "set",
    "reset",
    "show",
    "use",
    "pragma",
    "vacuum",
    "truncate",
    "drop",
    "call",
    "reindex",
];
/// Words after which a statement is never finished.
const UNFINISHED_ENDINGS: [&str; 93] = [
    "all",
    "alter",
    "analyse",
    "analyze",
    "and",
    "any",
    "array",
    "as",
    "between",
    "binary",
    "by",
    "case",
    "character",
    "collate",
    "conflict",
    "create",
    "cross",
    "default",
    "delete",
    "distinct",
    "div",
    "do",
    "drop",
    "duplicate",
    "else",
    "escape",
    "except",
    "exists",
    "explain",
    "for",
    "from",
    "full",
    "grant",
    "group",
    "having",
    "if",
    "ilike",
    "in",
    "index",
    "inner",
    "insert",
    "intersect",
    "interval",
    "into",
    "is",
    "join",
    "key",
    "lateral",
    "left",
    "like",
    "limit",
    "mod",
    "natural",
    "not",
    "of",
    "offset",
    "on",
    "only",
    "or",
    "order",
    "outer",
    "over",
    "partition",
    "recursive",
    "regexp",
    "release",
    "returning",
    "revoke",
    "right",
    "rlike",
    "row",
    "savepoint",
    "select",
    "set",
    "show",
    "similar",
    "some",
    "table",
    "then",
    "to",
    "truncate",
    "union",
    "use",
    "using",
    "value",
    "values",
    "verbose",
    "view",
    "when",
    "where",
    "window",
    "with",
    "xor",
];
const EXPLAINING_HEADS: [&str; 5] = ["explain", "describe", "desc", "analyze", "analyse"];
const MAIN_VERBS: [&str; 6] = ["select", "insert", "update", "delete", "replace", "merge"];
const CREATE_MODIFIERS: [&str; 10] = [
    "or",
    "replace",
    "temp",
    "temporary",
    "unique",
    "unlogged",
    "global",
    "local",
    "foreign",
    "virtual",
];
/// Objects whose definition cannot carry a statement of its own, unlike views, routines,
/// triggers, rules and schemas.
const PLAIN_OBJECTS: [&str; 8] = [
    "index",
    "sequence",
    "type",
    "extension",
    "database",
    "domain",
    "role",
    "user",
];

/// What kind of statement has been read so far, with what it still needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Head {
    Start,
    /// `EXPLAIN` and friends, before the verb they explain: splitting here could run it.
    Explaining,
    /// A `WITH` list before its main verb.
    With,
    Select {
        grouped: bool,
    },
    Insert {
        has_body: bool,
        upsert: bool,
    },
    Update {
        has_set: bool,
    },
    Creating,
    CreateTable,
    CreateObject,
    Simple,
    Never,
}

#[derive(Debug)]
pub(crate) struct StatementShape {
    dialect: Dialect,
    head: Head,
    parenthesis_depth: usize,
    last: Option<Token>,
    before_last: Option<Token>,
    has_executable_comment: bool,
}

impl StatementShape {
    pub(crate) fn new(dialect: Dialect) -> Self {
        Self {
            dialect,
            head: Head::Start,
            parenthesis_depth: 0,
            last: None,
            before_last: None,
            has_executable_comment: false,
        }
    }

    /// Feeds every token of the current statement except whitespace.
    pub(crate) fn feed(&mut self, token: &Token, source: &str) {
        // @NOTE: the server runs the body of an executable comment, which this cannot read.
        self.has_executable_comment |= token.kind == TokenKind::ExecutableComment;
        if token.kind.is_trivia() {
            return;
        }
        let text = token.text(source);
        match text {
            "(" | "[" | "{" => self.parenthesis_depth += 1,
            ")" | "]" | "}" => self.parenthesis_depth = self.parenthesis_depth.saturating_sub(1),
            _ => {}
        }
        let word = (token.kind == TokenKind::Word).then_some(text);
        if self.head == Head::Start {
            self.head = word.map_or(Head::Never, head_of);
        } else if self.parenthesis_depth == 0
            && let Some(word) = word
        {
            self.head = self.advance(word, source);
        }
        self.before_last = self.last;
        self.last = Some(*token);
    }

    fn advance(&self, word: &str, source: &str) -> Head {
        let is = |expected: &str| word.eq_ignore_ascii_case(expected);
        match self.head {
            Head::Explaining if is("with") => Head::With,
            Head::Explaining if is_one_of(word, &MAIN_VERBS) => head_of(word),
            Head::With if self.follows_parenthesis(source) && is_one_of(word, &MAIN_VERBS) => {
                head_of(word)
            }
            Head::Select { grouped } => Head::Select {
                grouped: grouped || is("group"),
            },
            Head::Insert { has_body, upsert } => Head::Insert {
                has_body: has_body || is("values") || is("value") || is("select") || is("set"),
                upsert: upsert || is("conflict") || is("duplicate"),
            },
            Head::Update { has_set } => Head::Update {
                has_set: has_set || is("set"),
            },
            Head::Creating if is("table") => Head::CreateTable,
            Head::Creating if is_one_of(word, &PLAIN_OBJECTS) => Head::CreateObject,
            Head::Creating if is_one_of(word, &CREATE_MODIFIERS) => Head::Creating,
            Head::Creating => Head::Never,
            // @NOTE: `BEGIN [NOT] ATOMIC` opens a compound statement.
            Head::Simple if is("atomic") => Head::Never,
            head => head,
        }
    }

    fn follows_parenthesis(&self, source: &str) -> bool {
        self.last.is_some_and(|token| token.text(source) == ")")
    }

    /// Whether a blank line between the statement so far and `next` separates two statements.
    pub(crate) fn may_end_before(&self, next: &Token, source: &str) -> bool {
        if self.parenthesis_depth > 0 || self.has_executable_comment || next.kind != TokenKind::Word
        {
            return false;
        }
        let next = next.text(source);
        self.starts_a_statement(next) && self.accepts_end(next) && !self.ends_unfinished(source)
    }

    fn starts_a_statement(&self, word: &str) -> bool {
        let own: &[&str] = match self.dialect {
            Dialect::Postgres => &POSTGRES_STARTS,
            Dialect::MySql => &MYSQL_STARTS,
            Dialect::Sqlite => &SQLITE_STARTS,
        };
        is_one_of(word, &COMMON_STARTS) || is_one_of(word, own)
    }

    fn accepts_end(&self, next: &str) -> bool {
        let is = |expected: &str| next.eq_ignore_ascii_case(expected);
        match self.head {
            Head::Start | Head::Explaining | Head::With | Head::Creating | Head::Never => false,
            // @NOTE: `GROUP BY ... WITH ROLLUP`.
            Head::Select { grouped } => !(grouped && is("with")),
            // @NOTE: `ON CONFLICT DO UPDATE` is followed by `SET`.
            Head::Insert { has_body, upsert } => has_body && !(upsert && is("set")),
            Head::Update { has_set } => has_set,
            // @NOTE: MySQL takes a query right after the table definition, without `AS`.
            Head::CreateTable if self.dialect == Dialect::MySql => {
                !(is("select") || is("replace") || is("with") || is("start") || is("comment"))
            }
            Head::CreateTable | Head::CreateObject => !(is("with") || is("start")),
            Head::Simple => true,
        }
    }

    fn ends_unfinished(&self, source: &str) -> bool {
        let Some(last) = self.last else {
            return true;
        };
        let text = last.text(source);
        let previous_is = |expected: &str| {
            self.before_last
                .is_some_and(|token| token.text(source).eq_ignore_ascii_case(expected))
        };
        match last.kind {
            TokenKind::Word => {
                is_one_of(text, &UNFINISHED_ENDINGS)
                    // @NOTE: `ON COMMIT DROP` and `ON COMMIT DELETE ROWS`.
                    || (text.eq_ignore_ascii_case("commit") && previous_is("on"))
            }
            TokenKind::Operator => !(text == "*" && previous_is("returning")),
            TokenKind::Punctuation => !matches!(text, ")" | "]" | "}"),
            TokenKind::Unknown => true,
            _ => false,
        }
    }
}

fn head_of(word: &str) -> Head {
    let is = |expected: &str| word.eq_ignore_ascii_case(expected);
    if is_one_of(word, &EXPLAINING_HEADS) {
        Head::Explaining
    } else if is("with") {
        Head::With
    } else if is("select") {
        Head::Select { grouped: false }
    } else if is("insert") || is("replace") {
        Head::Insert {
            has_body: false,
            upsert: false,
        }
    } else if is("update") {
        Head::Update { has_set: false }
    } else if is("create") {
        Head::Creating
    } else if is_one_of(word, &SIMPLE_HEADS) {
        Head::Simple
    } else {
        Head::Never
    }
}

fn is_one_of(word: &str, list: &[&str]) -> bool {
    list.iter().any(|known| word.eq_ignore_ascii_case(known))
}

/// Two line breaks in one whitespace run, so at least one line holds nothing.
pub(crate) fn is_blank_line(token: &Token, source: &str) -> bool {
    token.kind == TokenKind::Whitespace
        && token
            .text(source)
            .bytes()
            .filter(|&byte| byte == b'\n')
            .count()
            >= 2
}
