//! Whether the last installer did its work, asked at the next start: it runs after DBased has
//! quit, so nobody else can tell (docs/PROJECT.md 33.5).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use semver::Version;

/// Holds the version the installer was started for.
const PENDING_NAME: &str = "install-pending";
/// Written by the installer, and kept until the next one.
const LOG_NAME: &str = "install.log";

/// An installer that left the earlier version in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedUpdate {
    /// The version that was not installed.
    pub version: String,
    /// Where the installer said what it did.
    pub log: PathBuf,
}

pub(super) fn log_path(downloads: &Path) -> PathBuf {
    downloads.join(LOG_NAME)
}

pub(super) fn expect(downloads: &Path, version: &Version) -> io::Result<()> {
    fs::write(downloads.join(PENDING_NAME), version.to_string())
}

pub(super) fn forget(downloads: &Path) {
    fs::remove_file(downloads.join(PENDING_NAME)).ok();
}

/// What was expected and did not happen, said once.
pub(super) fn take(downloads: &Path, running: &Version) -> Option<FailedUpdate> {
    let text = fs::read_to_string(downloads.join(PENDING_NAME)).ok()?;
    forget(downloads);
    let expected = Version::parse(text.trim()).ok()?;
    if running.cmp_precedence(&expected).is_ge() {
        return None;
    }
    Some(FailedUpdate {
        version: expected.to_string(),
        log: log_path(downloads),
    })
}
