use std::{collections::HashMap, path::PathBuf};

use super::{Retry, WorkAtRisk, is_refusal, retry_for};
use dbased_commands::{
    BrowseId, ConnectionId, ErrorInfo, ErrorKind, ExecuteTarget, RequestId, TabId, TlsMode,
};

/// The dialog's "Test connection" result, straight from the request's terminal event.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TestStatus {
    #[default]
    Idle,
    Testing,
    Success,
    Failed(String),
    /// The server could not be accepted (docs/PROJECT.md 28.1).
    Refused {
        message: String,
        /// The weaker way the dialog may offer, if any.
        retry: Option<Retry>,
        /// Whether choosing the authority file could fix it.
        choose_file: bool,
    },
}

/// Where a `SaveConnection` from the connection dialog stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SaveStatus {
    #[default]
    Idle,
    Saving,
    Saved(ConnectionId),
    Failed(String),
}

/// Where the dialog's "Create new file" stands (docs/PROJECT.md 12.2).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CreateFileStatus {
    #[default]
    Idle,
    Creating {
        request: RequestId,
        path: PathBuf,
    },
    /// The dialog has not taken the new file's path yet.
    Created(PathBuf),
    Failed(String),
}

/// An `Execute` the Core refused for want of a password: replayed once connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingExecute {
    pub tab: TabId,
    pub script: String,
    pub target: ExecuteTarget,
    /// Whether the user agreed to what it writes; a replay after a password keeps it.
    pub confirmed: bool,
    /// The waiting statements the user agreed MySQL may save by itself (Part 27).
    pub allowed_commit: Option<u32>,
}

/// What to carry on with once a connection that needed a password is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resume {
    Execute(PendingExecute),
    /// The user expanded the connection in the explorer.
    Expand,
    /// The user asked for the rows of a restored browse tab.
    LoadBrowse(BrowseId),
}

/// The password prompt (docs/PROJECT.md 5.1): shown when a Connect or an Execute fails
/// with `PasswordRequired`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordPrompt {
    pub connection: ConnectionId,
    pub resume: Option<Resume>,
}

/// What a delete confirmation tells the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteConfirmation {
    pub connection: ConnectionId,
    pub name: String,
    pub open_tabs: usize,
    pub at_risk: WorkAtRisk,
}

impl DeleteConfirmation {
    pub fn message(&self) -> String {
        let base = tr!("confirm.delete_question", name = self.name);
        let tabs = match self.open_tabs {
            0 => base,
            count => format!("{base} {}", tr_count!("confirm.delete_tabs", count)),
        };
        if self.at_risk.is_empty() {
            return tabs;
        }
        format!("{tabs} {}", self.at_risk.consequence())
    }
}

/// What a request in flight was for, so its terminal event can be routed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    Test {
        host: String,
        tls: TlsMode,
    },
    Save,
    /// A save the user did not see: "remember this password" from the prompt.
    SilentSave,
    Delete,
    Disconnect,
    CreateFile,
    Connect {
        connection: ConnectionId,
        resume: Option<Resume>,
    },
    /// The save of a weaker mode the user accepted, followed by a connect.
    AllowRetry(ConnectionId),
}

/// What the state must do after a request ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Not a connection request, or nothing more to do.
    None,
    Replay(PendingExecute),
    /// Load the children of the connection the user expanded.
    Expand(ConnectionId),
    LoadBrowse(BrowseId),
    Notice(String),
    /// A connect did not accept the server: the notice says why, and may offer a retry.
    Refused {
        connection: ConnectionId,
        error: Box<ErrorInfo>,
    },
}

fn test_failure(error: &ErrorInfo, host: &str, tls: TlsMode) -> TestStatus {
    if !is_refusal(&error.kind) {
        return TestStatus::Failed(crate::i18n::error_message(error));
    }
    let unknown_authority = error.kind == ErrorKind::TlsUnknownAuthority;
    TestStatus::Refused {
        message: crate::certificate_texts::refusal(error, host, tls),
        retry: retry_for(&error.kind, tls),
        choose_file: unknown_authority && tls == TlsMode::VerifyFull,
    }
}

/// Requests of the connection features and their dialogs' progress (docs/PROJECT.md
/// 11.1), free of GPUI.
#[derive(Debug, Default)]
pub struct ConnectionFlow {
    pub test: TestStatus,
    pub save: SaveStatus,
    pub create_file: CreateFileStatus,
    pub password_prompt: Option<PasswordPrompt>,
    pending: HashMap<RequestId, Pending>,
    executes: HashMap<RequestId, PendingExecute>,
}

impl ConnectionFlow {
    /// A fresh dialog starts without the last one's results.
    pub fn reset_dialog(&mut self) {
        self.test = TestStatus::Idle;
        self.save = SaveStatus::Idle;
        self.create_file = CreateFileStatus::Idle;
    }

    /// An edit makes the last test result stale; a test in flight is left alone.
    pub fn clear_test_result(&mut self) {
        if matches!(
            self.test,
            TestStatus::Success | TestStatus::Failed(_) | TestStatus::Refused { .. }
        ) {
            self.test = TestStatus::Idle;
        }
    }

    /// The new file's path, handed out once.
    pub fn take_created_file(&mut self) -> Option<PathBuf> {
        let CreateFileStatus::Created(path) = &self.create_file else {
            return None;
        };
        let path = path.clone();
        self.create_file = CreateFileStatus::Idle;
        Some(path)
    }

    /// An edit makes an earlier failure stale.
    pub fn clear_create_failure(&mut self) {
        if matches!(self.create_file, CreateFileStatus::Failed(_)) {
            self.create_file = CreateFileStatus::Idle;
        }
    }

    /// The path being created, if `request` is the one the open dialog waits for.
    fn creating(&self, request: RequestId) -> Option<PathBuf> {
        match &self.create_file {
            CreateFileStatus::Creating {
                request: waiting,
                path,
            } if *waiting == request => Some(path.clone()),
            _ => None,
        }
    }

    pub fn track(&mut self, request: RequestId, pending: Pending) {
        self.pending.insert(request, pending);
    }

    pub fn track_execute(&mut self, request: RequestId, execute: PendingExecute) {
        self.executes.insert(request, execute);
    }

    pub fn execution(&self, request: RequestId) -> Option<&PendingExecute> {
        self.executes.get(&request)
    }

    /// Forgets an execution that ended; `Some` when it was tracked.
    pub fn take_execute(&mut self, request: RequestId) -> Option<PendingExecute> {
        self.executes.remove(&request)
    }

    /// `Some` when the user accepted a weaker mode for the saved connection: connect it.
    pub fn saved(&mut self, request: RequestId, id: ConnectionId) -> Option<ConnectionId> {
        match self.pending.get(&request) {
            Some(Pending::Save) => {
                self.pending.remove(&request);
                self.save = SaveStatus::Saved(id);
                None
            }
            Some(Pending::AllowRetry(connection)) => {
                let connection = *connection;
                self.pending.remove(&request);
                Some(connection)
            }
            _ => None,
        }
    }

    pub fn completed(&mut self, request: RequestId) -> Outcome {
        match self.pending.remove(&request) {
            Some(Pending::Test { .. }) => {
                self.test = TestStatus::Success;
                Outcome::None
            }
            Some(Pending::CreateFile) => {
                if let Some(path) = self.creating(request) {
                    self.create_file = CreateFileStatus::Created(path);
                }
                Outcome::None
            }
            Some(Pending::Connect {
                resume: Some(Resume::Execute(execute)),
                ..
            }) => Outcome::Replay(execute),
            Some(Pending::Connect {
                connection,
                resume: Some(Resume::Expand),
            }) => Outcome::Expand(connection),
            Some(Pending::Connect {
                resume: Some(Resume::LoadBrowse(browse)),
                ..
            }) => Outcome::LoadBrowse(browse),
            _ => Outcome::None,
        }
    }

    /// `None` when the request is not one of ours.
    pub fn failed(&mut self, request: RequestId, error: &ErrorInfo) -> Option<Outcome> {
        let pending = self.pending.remove(&request)?;
        let outcome = match pending {
            Pending::Test { host, tls } => {
                self.test = test_failure(error, &host, tls);
                Outcome::None
            }
            Pending::Save => {
                self.save = SaveStatus::Failed(crate::i18n::error_message(error));
                Outcome::None
            }
            Pending::CreateFile => {
                // @NOTE: with its dialog gone, the failure still has to reach the user.
                if self.creating(request).is_none() {
                    return Some(Outcome::Notice(crate::i18n::error_message(error)));
                }
                self.create_file = CreateFileStatus::Failed(crate::i18n::error_message(error));
                Outcome::None
            }
            Pending::Connect { connection, resume } => match &error.kind {
                ErrorKind::PasswordRequired => {
                    self.ask_password(connection, resume);
                    Outcome::None
                }
                kind if is_refusal(kind) => Outcome::Refused {
                    connection,
                    error: Box::new(error.clone()),
                },
                _ => Outcome::Notice(crate::i18n::error_message(error)),
            },
            Pending::SilentSave
            | Pending::Delete
            | Pending::Disconnect
            | Pending::AllowRetry(_) => Outcome::Notice(crate::i18n::error_message(error)),
        };
        Some(outcome)
    }

    /// The connection a still pending request is connecting for an explorer expansion.
    pub fn expanding(&self, request: RequestId) -> Option<ConnectionId> {
        match self.pending.get(&request) {
            Some(Pending::Connect {
                connection,
                resume: Some(Resume::Expand),
            }) => Some(*connection),
            _ => None,
        }
    }

    pub fn ask_password(&mut self, connection: ConnectionId, resume: Option<Resume>) {
        self.password_prompt = Some(PasswordPrompt { connection, resume });
    }
}
