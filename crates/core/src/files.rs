//! Writing files so that a crash or a power cut leaves the old content or the new one, never
//! half of it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

const RENAME_ATTEMPTS: u32 = 3;
const RENAME_PAUSE: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// A replaced file keeps its permissions.
    Unchanged,
    /// Readable only by the user; on Windows the directory's inherited permissions apply.
    OwnerOnly,
}

pub(crate) fn replace_atomically(target: &Path, contents: &[u8], access: Access) -> io::Result<()> {
    let temporary = with_suffix(target, ".tmp");
    let written = write_synced(&temporary, target, contents, access)
        .and_then(|()| rename_with_retries(&temporary, target));
    if written.is_err() {
        fs::remove_file(&temporary).ok();
        return written;
    }
    sync_directory(target)
}

/// Creates the directory and its parents, those it creates readable only by the user.
pub(crate) fn create_private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

pub(crate) fn owner_only(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options
}

pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn write_synced(
    temporary: &Path,
    target: &Path,
    contents: &[u8],
    access: Access,
) -> io::Result<()> {
    // @NOTE: a leftover temporary file would keep its own permissions.
    fs::remove_file(temporary).ok();
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    if access == Access::OwnerOnly {
        owner_only(&mut options);
    }
    let mut file = options.open(temporary)?;
    if access == Access::Unchanged
        && let Ok(existing) = fs::metadata(target)
    {
        file.set_permissions(existing.permissions())?;
    }
    file.write_all(contents)?;
    file.sync_all()
}

// @NOTE: on Windows an antivirus may hold the file for a moment.
fn rename_with_retries(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 1..RENAME_ATTEMPTS {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        std::thread::sleep(RENAME_PAUSE);
    }
    fs::rename(from, to)
}

// @NOTE: without this a power cut can forget the rename itself. Windows cannot open a
// directory this way.
fn sync_directory(target: &Path) -> io::Result<()> {
    if cfg!(unix)
        && let Some(parent) = target.parent()
    {
        File::open(parent)?.sync_all()?;
    }
    Ok(())
}
