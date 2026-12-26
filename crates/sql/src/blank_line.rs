//! Decides whether a blank line may end a statement (docs/PROJECT.md 9.4.1). It is not a
//! grammar: it splits only when it recognises both sides, and keeps the text whole otherwise.

use crate::scanner::Scanner;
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
const CREATE_MODIFIERS: [&str; 13] = [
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
    "materialized",
    "recursive",
    "constraint",
];
/// Objects whose definition cannot carry a statement of its own, unlike views, routines,
/// triggers and rules.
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

/// What may follow a whole `ALTER`; its own actions (`add`, `drop`, `set`...) need more context.
const AFTER_ALTER: [&str; 13] = [
    "select",
    "insert",
    "update",
    "delete",
    "create",
    "explain",
    "begin",
    "commit",
    "rollback",
    "savepoint",
    "show",
    "grant",
    "revoke",
];
/// `ALTER` statements that take other statements, or their verbs, as part of themselves.
const ALTER_WITH_STATEMENTS: [&str; 4] = ["default", "extension", "event", "server"];
/// Objects that tell `DROP TABLE t` from the action `DROP column` of an `ALTER TABLE`.
const TOP_LEVEL_OBJECTS: [&str; 11] = [
    "table",
    "view",
    "materialized",
    "schema",
    "database",
    "function",
    "procedure",
    "trigger",
    "sequence",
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
    With {
        view: bool,
    },
    Select {
        /// A `WITH` may still follow: `WITH ROLLUP`, or a view's `WITH NO DATA`.
        takes_with: bool,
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
    CreateSchema,
    CreateView {
        has_as: bool,
    },
    /// A Postgres routine or `DO`, whole once its quoted body was read.
    Routine {
        has_body: bool,
    },
    /// A Postgres trigger, whole once it says what it executes.
    Trigger {
        has_action: bool,
    },
    Alter,
    Grant {
        has_target: bool,
    },
    Comment,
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
            self.head = word.map_or(Head::Never, |word| head_of(word, self.dialect));
        } else if self.parenthesis_depth == 0
            && let Some(word) = word
        {
            self.head = self.advance(word, source);
        }
        if token.kind == TokenKind::DollarString
            && let Head::Routine { has_body } = &mut self.head
        {
            *has_body = true;
        }
        self.before_last = self.last;
        self.last = Some(*token);
    }

    fn advance(&self, word: &str, source: &str) -> Head {
        let is = |expected: &str| word.eq_ignore_ascii_case(expected);
        match self.head {
            Head::Explaining if is("with") => Head::With { view: false },
            Head::Explaining if is_one_of(word, &MAIN_VERBS) => head_of(word, self.dialect),
            Head::With { view: true } if self.follows_parenthesis(source) && is("select") => {
                Head::Select { takes_with: true }
            }
            Head::With { view: false }
                if self.follows_parenthesis(source) && is_one_of(word, &MAIN_VERBS) =>
            {
                head_of(word, self.dialect)
            }
            Head::Select { takes_with } => Head::Select {
                takes_with: takes_with || is("group"),
            },
            Head::Insert { has_body, upsert } => Head::Insert {
                has_body: has_body || is("values") || is("value") || is("select") || is("set"),
                upsert: upsert || is("conflict") || is("duplicate"),
            },
            Head::Update { has_set } => Head::Update {
                has_set: has_set || is("set"),
            },
            Head::Creating if is("table") => Head::CreateTable,
            Head::Creating if is("schema") => Head::CreateSchema,
            Head::Creating if is("view") => Head::CreateView { has_as: false },
            Head::Creating if self.dialect == Dialect::Postgres && is("trigger") => {
                Head::Trigger { has_action: false }
            }
            Head::Creating
                if self.dialect == Dialect::Postgres && (is("function") || is("procedure")) =>
            {
                Head::Routine { has_body: false }
            }
            Head::Creating if is_one_of(word, &PLAIN_OBJECTS) => Head::CreateObject,
            Head::Creating if is_one_of(word, &CREATE_MODIFIERS) => Head::Creating,
            Head::Creating => Head::Never,
            // @NOTE: Postgres takes objects inside `CREATE SCHEMA s CREATE TABLE ...`; written that
            // way, on purpose, the whole is one statement.
            Head::CreateSchema if is("create") || is("grant") => Head::Never,
            Head::CreateView { has_as: false } => Head::CreateView { has_as: is("as") },
            Head::CreateView { has_as: true } if is("with") => Head::With { view: true },
            Head::CreateView { has_as: true } if is("select") => Head::Select { takes_with: true },
            // @NOTE: a body that is not quoted holds statements of its own.
            Head::Routine { .. } if is("atomic") || is("return") => Head::Never,
            Head::Trigger { has_action } => Head::Trigger {
                has_action: has_action || is("execute"),
            },
            Head::Alter
                if self.last_is("alter", source) && is_one_of(word, &ALTER_WITH_STATEMENTS) =>
            {
                Head::Never
            }
            Head::Grant { has_target } => Head::Grant {
                has_target: has_target || is("to") || is("from"),
            },
            // @NOTE: `BEGIN [NOT] ATOMIC` opens a compound statement.
            Head::Simple if is("atomic") => Head::Never,
            head => head,
        }
    }

    fn last_is(&self, expected: &str, source: &str) -> bool {
        self.last
            .is_some_and(|token| token.text(source).eq_ignore_ascii_case(expected))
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
        let word = next.text(source);
        if !self.starts_a_statement(word) || self.ends_unfinished(source) {
            return false;
        }
        if self.head == Head::Alter {
            return self.ends_alter(word, next.span.end, source);
        }
        self.accepts_end(word, source)
    }

    fn starts_a_statement(&self, word: &str) -> bool {
        let own: &[&str] = match self.dialect {
            Dialect::Postgres => &POSTGRES_STARTS,
            Dialect::MySql => &MYSQL_STARTS,
            Dialect::Sqlite => &SQLITE_STARTS,
        };
        is_one_of(word, &COMMON_STARTS) || is_one_of(word, own)
    }

    fn ends_alter(&self, next: &str, next_end: usize, source: &str) -> bool {
        if is_one_of(next, &AFTER_ALTER) {
            return true;
        }
        let is = |expected: &str| next.eq_ignore_ascii_case(expected);
        let following = || word_after(next_end, source, self.dialect);
        if is("drop") || is("alter") {
            return following().is_some_and(|word| is_one_of(word, &TOP_LEVEL_OBJECTS));
        }
        // @NOTE: MySQL has `TRUNCATE PARTITION` and `COMMENT 'text'` as actions.
        let expected = match () {
            () if is("truncate") => "table",
            () if is("comment") => "on",
            () => return false,
        };
        following().is_some_and(|word| word.eq_ignore_ascii_case(expected))
    }

    fn accepts_end(&self, next: &str, source: &str) -> bool {
        let is = |expected: &str| next.eq_ignore_ascii_case(expected);
        match self.head {
            Head::Start
            | Head::Explaining
            | Head::With { .. }
            | Head::Creating
            | Head::CreateView { .. }
            | Head::Alter
            | Head::Never => false,
            Head::Select { takes_with } => !(takes_with && is("with")),
            // @NOTE: `ON CONFLICT DO UPDATE` is followed by `SET`.
            Head::Insert { has_body, upsert } => has_body && !(upsert && is("set")),
            Head::Update { has_set } => has_set,
            // @NOTE: MySQL takes a query right after the table definition, without `AS`.
            Head::CreateTable if self.dialect == Dialect::MySql => {
                !(is("select") || is("replace") || is("with") || is("start") || is("comment"))
            }
            Head::CreateTable | Head::CreateObject => !(is("with") || is("start")),
            Head::CreateSchema => {
                !self.last_is("schema", source) && !self.last_is("authorization", source)
            }
            // @NOTE: options may follow the body: `SET search_path = app`, `RESET ALL`.
            Head::Routine { has_body } => has_body && !(is("set") || is("reset")),
            Head::Trigger { has_action } => has_action && self.follows_parenthesis(source),
            Head::Grant { has_target } => has_target && !is("with"),
            // @NOTE: `COMMENT ON ... IS 'text'`, or `NULL`.
            Head::Comment => {
                self.last.is_some_and(|token| token.kind != TokenKind::Word)
                    || self.last_is("null", source)
            }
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

/// The first word after `offset`, over whitespace and comments.
fn word_after(offset: usize, source: &str, dialect: Dialect) -> Option<&str> {
    let mut scanner = Scanner::new(source, dialect);
    scanner.skip_to(offset);
    let token = scanner.find(|token| !token.kind.is_trivia())?;
    (token.kind == TokenKind::Word).then(|| token.text(source))
}

fn head_of(word: &str, dialect: Dialect) -> Head {
    let is = |expected: &str| word.eq_ignore_ascii_case(expected);
    if is_one_of(word, &EXPLAINING_HEADS) {
        Head::Explaining
    } else if is("with") {
        Head::With { view: false }
    } else if is("select") {
        Head::Select { takes_with: false }
    } else if is("insert") || is("replace") {
        Head::Insert {
            has_body: false,
            upsert: false,
        }
    } else if is("update") {
        Head::Update { has_set: false }
    } else if is("create") {
        Head::Creating
    } else if is("alter") {
        Head::Alter
    } else if is("grant") || is("revoke") {
        Head::Grant { has_target: false }
    } else if dialect == Dialect::Postgres && is("comment") {
        Head::Comment
    } else if dialect == Dialect::Postgres && is("do") {
        Head::Routine { has_body: false }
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
