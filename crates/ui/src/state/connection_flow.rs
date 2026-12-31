use std::{collections::HashMap, path::PathBuf};

use super::parameters::RunValues;
use super::{
    Retry, WorkAtRisk, is_refusal, retry_for,
    ssh_flow::{Questions, Retest, Saved, Target, Tested, Typed},
};
use dbased_commands::{
    BrowseId, ConnectionId, ErrorInfo, ErrorKind, ExecuteTarget, RequestId, ServerEndpoint,
    SshLogin, TabId, TlsMode,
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
    /// What the parameters in the text are sent as (Part 29).
    pub values: RunValues,
    /// The results of earlier runs stay, and this one's are added to them.
    pub keep_results: bool,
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
    /// `server` is `None` for a database file.
    Test {
        name: String,
        server: Option<Box<ServerEndpoint>>,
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
    /// A key being trusted or forgotten, after which the target is tried again.
    HostKey {
        target: Target,
        typed: Typed,
    },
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
    Reconnect {
        connection: ConnectionId,
        resume: Option<Resume>,
        typed: Typed,
    },
    Notice(String),
    /// A connect did not accept the server: the notice says why, and may offer a retry.
    Refused {
        connection: ConnectionId,
        error: Box<ErrorInfo>,
    },
}

fn test_failure(error: &ErrorInfo, server: Option<&ServerEndpoint>) -> TestStatus {
    let Some(server) = server.filter(|_| is_refusal(&error.kind)) else {
        return TestStatus::Failed(crate::i18n::error_message(error));
    };
    let unknown_authority = error.kind == ErrorKind::TlsUnknownAuthority;
    TestStatus::Refused {
        message: crate::certificate_texts::refusal(error, server),
        retry: retry_for(&error.kind, server),
        choose_file: unknown_authority && server.tls == TlsMode::VerifyFull,
    }
}

/// Requests of the connection features and their dialogs' progress (docs/PROJECT.md
/// 11.1), free of GPUI.
#[derive(Debug, Default)]
pub struct ConnectionFlow {
    pub test: TestStatus,
    pub save: SaveStatus,
    pub create_file: CreateFileStatus,
    pub questions: Questions,
    /// Set when the last test's SSH login was refused, so the dialog drops the passphrase it
    /// was given and the next test asks again.
    pub login_refused: bool,
    typed: HashMap<RequestId, Typed>,
    pending: HashMap<RequestId, Pending>,
    executes: HashMap<RequestId, PendingExecute>,
}

impl ConnectionFlow {
    /// A fresh dialog starts without the last one's results.
    pub fn reset_dialog(&mut self) {
        self.test = TestStatus::Idle;
        self.save = SaveStatus::Idle;
        self.create_file = CreateFileStatus::Idle;
        self.login_refused = false;
        self.questions.forget_test();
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

    /// Keeps what was typed for `request`, in case it has a question of its own.
    pub fn track_typed(&mut self, request: RequestId, typed: Typed) {
        self.typed.insert(request, typed);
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
        self.typed.remove(&request);
        match self.pending.remove(&request) {
            Some(Pending::HostKey { target, typed }) => match target {
                Target::Connect { connection, resume } => Outcome::Reconnect {
                    connection,
                    resume,
                    typed,
                },
                Target::Test(_) => {
                    self.questions.retest = Some(Retest::Again);
                    Outcome::None
                }
            },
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
    pub fn failed(
        &mut self,
        request: RequestId,
        error: &ErrorInfo,
        saved: Saved,
    ) -> Option<Outcome> {
        let pending = self.pending.remove(&request)?;
        let typed = self.typed.remove(&request).unwrap_or_default();
        let outcome = match pending {
            Pending::Test { name, server } => {
                self.test = test_failure(error, server.as_deref());
                self.login_refused = matches!(error.kind, ErrorKind::SshLoginRefused(_));
                // @NOTE: a database password the form lacks is only told, as before.
                if error.kind != ErrorKind::PasswordRequired {
                    let ssh = server.as_ref().and_then(|server| server.ssh.as_ref());
                    let password_login = ssh.is_some_and(|ssh| ssh.login == SshLogin::Password);
                    let tested = Tested {
                        name,
                        password_login,
                    };
                    // @NOTE: the question says what failed; a red line behind it would say it
                    // twice.
                    if self
                        .questions
                        .ask(error, Target::Test(tested), typed, saved)
                    {
                        self.test = TestStatus::Idle;
                    }
                }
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
            Pending::Connect { connection, resume } => {
                let target = Target::Connect { connection, resume };
                if self.questions.ask(error, target, typed, saved) {
                    Outcome::None
                } else if is_refusal(&error.kind) {
                    Outcome::Refused {
                        connection,
                        error: Box::new(error.clone()),
                    }
                } else {
                    Outcome::Notice(crate::i18n::error_message(error))
                }
            }
            // Nothing was connected: the connect waits for this save.
            Pending::AllowRetry(_) => {
                let error = crate::i18n::error_message(error);
                Outcome::Notice(tr!("tls.not_saved", error = error))
            }
            Pending::SilentSave
            | Pending::Delete
            | Pending::Disconnect
            | Pending::HostKey { .. } => Outcome::Notice(crate::i18n::error_message(error)),
        };
        Some(outcome)
    }

    /// The tab whose run waits for this connect.
    pub fn waiting_tab(&self, request: RequestId) -> Option<TabId> {
        match self.pending.get(&request) {
            Some(Pending::Connect {
                resume: Some(Resume::Execute(execute)),
                ..
            }) => Some(execute.tab),
            _ => None,
        }
    }

    pub fn connecting(&self, request: RequestId) -> Option<ConnectionId> {
        match self.pending.get(&request) {
            Some(Pending::Connect { connection, .. }) => Some(*connection),
            _ => None,
        }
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
}
