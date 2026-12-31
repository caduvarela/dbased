//! Taking connections to another machine (docs/PROJECT.md 33.3). Nothing here can hold a
//! password.

use crate::{ConnectionSettings, PathProblem};

/// What importing a file would do. Nothing was written yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPlan {
    pub id: ImportPlanId,
    /// In the order of the file.
    pub folders: Vec<PlannedFolder>,
    /// In the order of the file; `ImportConnections` answers each one.
    pub connections: Vec<PlannedConnection>,
    /// Keys of the file this version does not know, which were ignored.
    pub unknown_keys: u32,
}

/// Stands for the content of the file and of the saved connections the plan was made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImportPlanId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFolder {
    pub name: String,
    /// A saved folder has this name, and is used.
    pub exists: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedConnection {
    pub name: String,
    pub folder: Option<String>,
    pub found: ImportFound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportFound {
    New {
        settings: Box<ConnectionSettings>,
        warnings: Vec<ImportWarning>,
    },
    /// A saved connection is equal in every field.
    Same { settings: Box<ConnectionSettings> },
    /// A saved connection has this folder and name, and other fields.
    NameTaken {
        settings: Box<ConnectionSettings>,
        warnings: Vec<ImportWarning>,
        /// The name `ImportAction::Add` gives it.
        renamed: String,
        /// `ImportAction::Replace` forgets the saved passwords: it leads somewhere else.
        forgets_secrets: bool,
    },
    /// It cannot be imported; the others can.
    Invalid(ImportInvalid),
}

/// A looser setting than DBased suggests, shown before it is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportWarning {
    /// The server's identity is not checked, or the connection is not encrypted.
    WeakTls,
    /// Writes on production without a confirmation.
    WritesNotConfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportInvalid {
    Missing { field: String },
    BadValue { field: String },
    Path(PathProblem),
    UnknownFolder { name: String },
}

/// What to do with one connection of the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportAction {
    Skip,
    /// Under a free name when its own is taken.
    Add,
    /// Only for `ImportFound::NameTaken`.
    Replace,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportCounts {
    pub added: u32,
    pub replaced: u32,
    pub skipped: u32,
}

/// Why a file of connections cannot be read at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectionsFileProblem {
    /// Not a file of connections, or a cut one.
    Unreadable,
    Newer {
        format: u64,
    },
    TooLarge,
    TooMany,
    /// The answers do not fit the plan.
    AnswersMismatch,
}
