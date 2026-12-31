//! New versions of DBased (docs/PROJECT.md 33.5).

use std::path::PathBuf;

/// How this copy was installed, which decides what an update can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    WindowsInstaller,
    WindowsPortable,
    Deb,
    /// Unpacked in a folder the user can write.
    TarGz,
    /// Only the page of the release can help.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    /// Without a `v`.
    pub version: String,
    /// Plain text, as the release has it.
    pub notes: String,
    pub page: String,
    /// The bytes to download; `None` when there is no file for this installation or this
    /// build cannot verify one, so only the page is offered.
    pub bytes: Option<u64>,
    pub install: InstallKind,
}

/// A file that passed every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedUpdate {
    pub version: String,
    pub file: PathBuf,
    pub next: UpdateStep,
}

/// What is left to do once the file is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStep {
    /// `InstallUpdate`, after a normal quit was agreed to.
    Restart,
    ShowInFolder,
    /// The user runs it; DBased never asks for the administrator's password.
    RunCommand {
        command: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UpdateProblem {
    Unreachable,
    /// The server asked to wait.
    RateLimited {
        seconds: u64,
    },
    /// The answer could not be understood.
    BadAnswer,
    /// A signature, version, name, size or checksum is not the expected one. The file is gone.
    NotVerified,
    TooLarge,
    /// The release has no file for this installation.
    NoFile,
    /// This build holds no key, so it can verify nothing.
    NoKey,
    /// The file could not be written, or the installer could not be started.
    Storage,
    Cancelled,
    /// Nothing was downloaded, or the file changed since.
    NothingToInstall,
}
