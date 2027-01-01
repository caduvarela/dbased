//! How this copy was installed, which file of a release that needs, and putting it in place.
//! Nothing here asks for the administrator's password.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dbased_commands::{InstallKind, UpdateProblem, UpdateStep};
use flate2::read::GzDecoder;
use semver::Version;
use tar::{Archive, EntryType};

use super::{Launch, Ready, outcome, verify};
use crate::files::with_suffix;

/// What the installer is started with: progress only, no questions, then DBased again.
const INSTALLER_ARGUMENTS: [&str; 4] = ["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE=1"];
/// Ships beside the binary in the `tar.gz`.
const TARBALL_MARKER: &str = "THIRD-PARTY-LICENSES.txt";
/// Far above any binary of ours; an archive cannot fill the memory.
const BINARY_LIMIT: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum System {
    Linux,
    Windows,
    Other,
}

/// What tells the installations apart.
#[derive(Debug, Clone)]
pub(super) struct Machine {
    pub(super) system: System,
    pub(super) x86_64: bool,
    pub(super) executable: Option<PathBuf>,
    /// `/`, except in tests.
    pub(super) root: PathBuf,
}

impl Machine {
    pub(super) fn current() -> Self {
        let system = if cfg!(target_os = "linux") {
            System::Linux
        } else if cfg!(windows) {
            System::Windows
        } else {
            System::Other
        };
        Self {
            system,
            x86_64: cfg!(target_arch = "x86_64"),
            executable: std::env::current_exe().ok(),
            root: PathBuf::from("/"),
        }
    }

    pub(super) fn install_kind(&self) -> InstallKind {
        // @NOTE: releases carry files for x86-64 only.
        let Some(executable) = self.executable.as_deref().filter(|_| self.x86_64) else {
            return InstallKind::Other;
        };
        let Some(folder) = executable.parent() else {
            return InstallKind::Other;
        };
        match self.system {
            System::Windows if has_uninstaller(folder) => InstallKind::WindowsInstaller,
            System::Windows => InstallKind::WindowsPortable,
            System::Linux => self.linux_kind(executable, folder),
            System::Other => InstallKind::Other,
        }
    }

    fn linux_kind(&self, executable: &Path, folder: &Path) -> InstallKind {
        if executable == self.root.join("usr/bin/dbased") {
            return if self.owned_by_package() {
                InstallKind::Deb
            } else {
                InstallKind::Other
            };
        }
        // @NOTE: a build of one's own or another package manager's copy has no such file, and
        // must not be written over.
        let unpacked = executable.file_name().is_some_and(|name| name == "dbased")
            && folder.join(TARBALL_MARKER).is_file();
        if unpacked && is_writable(folder) {
            InstallKind::TarGz
        } else {
            InstallKind::Other
        }
    }

    fn owned_by_package(&self) -> bool {
        ["dbased.list", "dbased:amd64.list"].iter().any(|list| {
            let path = self.root.join("var/lib/dpkg/info").join(list);
            fs::read_to_string(path)
                .is_ok_and(|files| files.lines().any(|line| line == "/usr/bin/dbased"))
        })
    }
}

/// Inno Setup leaves `unins000.exe` beside what it installs.
fn has_uninstaller(folder: &Path) -> bool {
    let Ok(entries) = fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        name.strip_prefix("unins")
            .and_then(|rest| rest.strip_suffix(".exe"))
            .is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
    })
}

fn is_writable(folder: &Path) -> bool {
    let probe = folder.join(format!(".dbased-probe-{}", std::process::id()));
    let made = OpenOptions::new().write(true).create_new(true).open(&probe);
    let writable = made.is_ok();
    if writable {
        fs::remove_file(&probe).ok();
    }
    writable
}

/// The name of the release file for an installation, as `scripts/release` names them.
pub(super) fn file_name(kind: InstallKind, version: &Version) -> Option<String> {
    match kind {
        InstallKind::WindowsInstaller => Some(format!("dbased-{version}-windows-x64-setup.exe")),
        InstallKind::WindowsPortable => Some(format!("dbased-{version}-windows-x64.zip")),
        InstallKind::Deb => Some(format!("dbased_{version}_amd64.deb")),
        InstallKind::TarGz => Some(format!("dbased-{version}-linux-x64.tar.gz")),
        InstallKind::Other => None,
    }
}

pub(super) fn next_step(kind: InstallKind, file: &Path) -> UpdateStep {
    match kind {
        InstallKind::WindowsInstaller | InstallKind::TarGz => UpdateStep::Restart,
        InstallKind::Deb => UpdateStep::RunCommand {
            command: format!("sudo apt install {}", shell_quoted(file)),
        },
        InstallKind::WindowsPortable | InstallKind::Other => UpdateStep::ShowInFolder,
    }
}

// @NOTE: the user pastes it into a shell, and the path comes from their home directory.
fn shell_quoted(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\'', r"'\''");
    format!("'{text}'")
}

/// Uses the file only if it is still the verified one.
pub(super) fn apply(
    ready: &Ready,
    machine: &Machine,
    launch: &Launch,
) -> Result<(), UpdateProblem> {
    match ready.kind {
        InstallKind::WindowsInstaller => start_installer(ready, launch),
        InstallKind::TarGz => {
            let executable = machine
                .executable
                .as_deref()
                .ok_or(UpdateProblem::Storage)?;
            replace_binary(ready, executable)
        }
        InstallKind::Deb | InstallKind::WindowsPortable | InstallKind::Other => {
            Err(UpdateProblem::NothingToInstall)
        }
    }
}

/// Opens for reading; on Windows nobody can write, rename or delete it while it is open.
fn open_held(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        const SHARE_READ: u32 = 1;
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, SHARE_READ);
    }
    options.open(path)
}

fn start_installer(ready: &Ready, launch: &Launch) -> Result<(), UpdateProblem> {
    let held = open_held(&ready.file).map_err(|_| UpdateProblem::NothingToInstall)?;
    let unchanged = verify::matches(&held, ready.size, &ready.sha256)
        .map_err(|_| UpdateProblem::NothingToInstall)?;
    if !unchanged {
        return Err(UpdateProblem::NothingToInstall);
    }
    let downloads = ready.directory.parent().ok_or(UpdateProblem::Storage)?;
    let log = format!("/LOG={}", outcome::log_path(downloads).display());
    let mut arguments = INSTALLER_ARGUMENTS.to_vec();
    arguments.push(&log);
    outcome::expect(downloads, &ready.version).map_err(|_| UpdateProblem::Storage)?;
    let started = launch(&ready.file, &arguments);
    // @NOTE: held until the program is started, so it runs the bytes just verified.
    drop(held);
    started.map_err(|_| {
        outcome::forget(downloads);
        UpdateProblem::Storage
    })
}

pub(super) fn start_process(program: &Path, arguments: &[&str]) -> io::Result<()> {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(folder) = program.parent() {
        command.current_dir(folder);
    }
    command.spawn().map(drop)
}

/// Puts the binary of the archive where the running one is, keeping it as `dbased.previous`.
fn replace_binary(ready: &Ready, executable: &Path) -> Result<(), UpdateProblem> {
    // @NOTE: verified and unpacked from the same bytes in memory, so the file cannot change
    // in between.
    let mut archive = Vec::new();
    open_held(&ready.file)
        .and_then(|file| {
            file.take(ready.size.saturating_add(1))
                .read_to_end(&mut archive)
        })
        .map_err(|_| UpdateProblem::NothingToInstall)?;
    let unchanged = verify::matches(archive.as_slice(), ready.size, &ready.sha256)
        .map_err(|_| UpdateProblem::NothingToInstall)?;
    if !unchanged {
        return Err(UpdateProblem::NothingToInstall);
    }
    let folder = format!("dbased-{}-linux-x64", ready.version);
    let binary = binary_of(&archive, &folder)?;
    swap(executable, &binary).map_err(|_| UpdateProblem::Storage)
}

/// The `dbased` of the archive. Anything but plain files directly in `folder` refuses the
/// whole archive.
fn binary_of(archive: &[u8], folder: &str) -> Result<Vec<u8>, UpdateProblem> {
    let refused = |_| UpdateProblem::NotVerified;
    let mut archive = Archive::new(GzDecoder::new(archive));
    let inside = format!("{folder}/");
    let mut binary = None;
    for entry in archive.entries().map_err(refused)? {
        let mut entry = entry.map_err(refused)?;
        let path = String::from_utf8(entry.path_bytes().into_owned())
            .map_err(|_| UpdateProblem::NotVerified)?;
        let kind = entry.header().entry_type();
        if kind == EntryType::Directory && (path == folder || path == inside) {
            continue;
        }
        let name = path
            .strip_prefix(&inside)
            .filter(|name| is_plain_name(name))
            .ok_or(UpdateProblem::NotVerified)?;
        if kind != EntryType::Regular {
            return Err(UpdateProblem::NotVerified);
        }
        if name != "dbased" {
            continue;
        }
        let mut bytes = Vec::new();
        let read = entry
            .by_ref()
            .take(BINARY_LIMIT + 1)
            .read_to_end(&mut bytes);
        read.map_err(refused)?;
        let too_long = bytes.len() as u64 > BINARY_LIMIT;
        if too_long || bytes.is_empty() || binary.replace(bytes).is_some() {
            return Err(UpdateProblem::NotVerified);
        }
    }
    binary.ok_or(UpdateProblem::NotVerified)
}

fn is_plain_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\'])
}

// @NOTE: there is a binary at `executable` at every moment: the old one is linked aside and
// the new one renamed over it.
fn swap(executable: &Path, binary: &[u8]) -> io::Result<()> {
    // @NOTE: another window may have installed it already; going on would lose the version
    // before, kept as `.previous`.
    if fs::read(executable)? == binary {
        return Ok(());
    }
    let new = with_suffix(executable, ".new");
    let previous = with_suffix(executable, ".previous");
    fs::remove_file(&new).ok();
    let swapped = write_program(&new, binary).and_then(|()| {
        fs::remove_file(&previous).ok();
        // @NOTE: some file systems have no hard links.
        if fs::hard_link(executable, &previous).is_err() {
            fs::copy(executable, &previous)?;
        }
        fs::rename(&new, executable)
    });
    if swapped.is_err() {
        fs::remove_file(&new).ok();
    }
    swapped
}

fn write_program(path: &Path, binary: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(binary)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        file.set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    file.sync_all()
}
