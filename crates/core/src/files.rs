//! Writing files so that a crash or a power cut leaves the old content or the new one, never
//! half of it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use dbased_commands::StorageProblem;

const RENAME_ATTEMPTS: u32 = 3;
const RENAME_PAUSE: Duration = Duration::from_millis(50);
/// As many links as Linux follows before it gives up.
const LINK_HOPS: u32 = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// A replaced file keeps its permissions.
    Unchanged,
    /// Readable only by the user; on Windows the directory's inherited permissions apply.
    OwnerOnly,
}

pub(crate) fn replace_atomically(target: &Path, contents: &[u8], access: Access) -> io::Result<()> {
    // @NOTE: renaming over a symbolic link (common with dotfiles) would turn it into a plain
    // file and leave the one it points to stale.
    let target = &followed(target)?;
    let temporary = with_suffix(target, ".tmp");
    let written = write_synced(&temporary, target, contents, access)
        .and_then(|()| rename_with_retries(&temporary, target));
    if written.is_err() {
        fs::remove_file(&temporary).ok();
        return written;
    }
    sync_directory(target)
}

/// Where `path` leads through symbolic links, whether or not anything is there yet.
fn followed(path: &Path) -> io::Result<PathBuf> {
    let mut current = path.to_path_buf();
    for _ in 0..LINK_HOPS {
        let is_link =
            fs::symlink_metadata(&current).is_ok_and(|metadata| metadata.file_type().is_symlink());
        if !is_link {
            return Ok(current);
        }
        let link = fs::read_link(&current)?;
        // @NOTE: a relative link starts at the directory that holds it; `join` keeps an
        // absolute one as it is.
        current = current.parent().unwrap_or(Path::new("")).join(link);
    }
    Err(io::Error::other("too many levels of symbolic links"))
}

/// Creates the directory and its parents, those it creates readable only by the user.
pub(crate) fn create_private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Why the system refused to read or write, for the user's language.
pub(crate) fn storage_problem(error: &io::Error) -> StorageProblem {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => StorageProblem::DiskFull,
        io::ErrorKind::PermissionDenied => StorageProblem::PermissionDenied,
        io::ErrorKind::ReadOnlyFilesystem => StorageProblem::ReadOnly,
        _ => StorageProblem::Other {
            code: error.raw_os_error(),
        },
    }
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

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn a_linked_file_is_written_through_the_link() {
        let directory = tempfile::tempdir().unwrap();
        let dotfiles = directory.path().join("dotfiles");
        fs::create_dir(&dotfiles).unwrap();
        let existing = dotfiles.join("config.toml");
        fs::write(&existing, "old").unwrap();
        let absent = dotfiles.join("absent.toml");
        // @NOTE: one relative and one absolute, the second to a file not made yet.
        let to_existing = directory.path().join("config.toml");
        symlink("dotfiles/config.toml", &to_existing).unwrap();
        let to_absent = directory.path().join("absent.toml");
        symlink(&absent, &to_absent).unwrap();

        for link in [&to_existing, &to_absent] {
            replace_atomically(link, b"new", Access::Unchanged).unwrap();
            assert!(fs::symlink_metadata(link).unwrap().is_symlink());
        }

        assert_eq!(fs::read_to_string(existing).unwrap(), "new");
        assert_eq!(fs::read_to_string(absent).unwrap(), "new");
    }

    #[test]
    fn a_link_to_itself_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let link = directory.path().join("config.toml");
        symlink(&link, &link).unwrap();

        assert!(replace_atomically(&link, b"new", Access::Unchanged).is_err());
    }
}
