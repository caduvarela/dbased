//! What the cursor of a half-typed statement is asking for (docs/PROJECT.md 15.2). Not a
//! grammar and never an error: a wrong guess costs a poor list, not a wrong run.

mod clause;
mod cursor;
mod outputs;
mod table;
mod tree;
mod walk;

use crate::token::{Dialect, Span};

use self::cursor::Located;
use self::tree::Tree;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// No name can go here.
    Never(Silence),
    Table,
    Column,
    /// A column of the table being written to, or of both sides of `USING`.
    TargetColumn,
    /// A new name, an alias or a keyword.
    NewName,
    /// A statement the finder does not know.
    Unknown,
}

/// What the cursor is inside of when no name can go there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Silence {
    String,
    Comment,
    Number,
    Parameter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionContext {
    pub place: Place,
    /// What accepting replaces, quotes included; empty at the cursor.
    pub word: Span,
    /// The word before the cursor, without its opening quote.
    pub typed: String,
    /// The user opened a quote.
    pub quoted: bool,
    /// `a.` or `a.b.`
    pub qualifier: Vec<Name>,
    /// Innermost first. In `TargetColumn`, one relation is the target; several are the sides
    /// of `USING`, the joined one last.
    pub scopes: Vec<Scope>,
    /// The `WITH` names visible at the cursor.
    pub ctes: Vec<Cte>,
    /// Columns a `TargetColumn` list already names.
    pub listed: Vec<Name>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scope {
    pub relations: Vec<Relation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    pub alias: Option<Name>,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Table {
        schema: Option<Name>,
        name: Name,
    },
    /// A CTE, a subquery or a table function, with what is known of its columns.
    Query(Vec<Output>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Column(Name),
    /// `*` or `u.*`, over the `Relations` entry beside it.
    AllOf(Option<Name>),
    Relations(Vec<Relation>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cte {
    pub name: Name,
    pub outputs: Vec<Output>,
}

/// As written, without quotes; folding is the reader's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    pub text: String,
    pub quoted: bool,
}

/// `statement` is the one `split_statements` gives at the cursor, empty after a terminator.
/// `cursor` is a byte offset into it.
pub fn completion_context(statement: &str, cursor: usize, dialect: Dialect) -> CompletionContext {
    let mut cursor = cursor.min(statement.len());
    while !statement.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let located = match cursor::locate(statement, cursor, dialect) {
        Ok(located) => located,
        Err(silence) => return silent(cursor, silence),
    };
    let tree = Tree::build(statement, &located);
    let found = walk::context(&tree);
    let place = if located.after_unnamed_dot {
        Place::Unknown
    } else {
        found.place
    };
    let Located {
        word,
        typed,
        quoted,
        qualifier,
        ..
    } = located;
    let mut scopes = found.scopes;
    add_excluded(&mut scopes, &qualifier, found.excluded);
    CompletionContext {
        place,
        word,
        typed,
        quoted,
        qualifier,
        scopes,
        ctes: found.ctes,
        listed: found.listed,
    }
}

/// `excluded.` of `ON CONFLICT` stands for the row that was not inserted, shaped like the
/// target. It is added only when asked for, or every column would be listed twice.
fn add_excluded(scopes: &mut [Scope], qualifier: &[Name], excluded: Option<Relation>) {
    let asked = matches!(qualifier, [name] if name.text.eq_ignore_ascii_case("excluded"));
    if !asked {
        return;
    }
    if let (Some(scope), Some(relation)) = (scopes.first_mut(), excluded) {
        scope.relations.push(relation);
    }
}

fn silent(cursor: usize, silence: Silence) -> CompletionContext {
    CompletionContext {
        place: Place::Never(silence),
        word: Span {
            start: cursor,
            end: cursor,
        },
        typed: String::new(),
        quoted: false,
        qualifier: Vec::new(),
        scopes: Vec::new(),
        ctes: Vec::new(),
        listed: Vec::new(),
    }
}
