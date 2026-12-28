//! The read-only copies handed to the system's application (docs/PROJECT.md 23.5): each in a
//! directory of its own, deleted at quit, and what a crash left a day later at the next start.

use dbased_commands::CoreSentence;
use std::collections::hash_map::RandomState;

use etcetera::BaseStrategy as _;
use std::fs::{self, OpenOptions};
use std::hash::BuildHasher as _;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use dbased_commands::{OpenAs, safe_file_stem};

use crate::CoreError;
use crate::files::create_private_directory;

/// A copy this old belongs to a run that did not get to delete it.
const LEFTOVER_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Tries for a name that is not taken.
const NAME_ATTEMPTS: u32 = 4;

/// `<cache dir>/dbased/opened`; on Windows under `%LOCALAPPDATA%`.
pub fn default_directory() -> Result<PathBuf, CoreError> {
    let strategy = etcetera::choose_base_strategy().map_err(|error| {
        CoreError::Storage(format!(
            "{}{error}",
            CoreSentence::NoCacheDirectory.english()
        ))
    })?;
    Ok(strategy.cache_dir().join("dbased").join("opened"))
}

#[derive(Debug)]
pub(crate) struct OpenedFiles {
    root: Option<PathBuf>,
    /// The directories this run made.
    made: Mutex<Vec<PathBuf>>,
}

impl OpenedFiles {
    pub(crate) fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            made: Mutex::new(Vec::new()),
        }
    }

    /// Writes a copy the user can only read, never one that can be executed.
    pub(crate) fn write(&self, name: &str, kind: OpenAs, contents: &[u8]) -> io::Result<PathBuf> {
        let directory = self.new_directory()?;
        let file_name = format!("{}.{}", safe_file_stem(name), kind.extension());
        let path = directory.join(file_name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o400);
        options.open(&path)?.write_all(contents)?;
        make_read_only(&path)?;
        Ok(path)
    }

    /// At quit. A copy still held open (Windows) stays for the next start.
    pub(crate) fn remove_made(&self) {
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        for directory in made.drain(..) {
            remove_copy(&directory);
        }
    }

    /// At start.
    pub(crate) fn remove_leftovers(&self, now: SystemTime) {
        let Some(entries) = self.root.as_ref().and_then(|root| fs::read_dir(root).ok()) else {
            return;
        };
        for entry in entries.flatten() {
            // @NOTE: a link is not followed, so nothing outside the directory is touched.
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let age = metadata
                .modified()
                .ok()
                .and_then(|modified| now.duration_since(modified).ok());
            if metadata.is_dir() && age.is_some_and(|age| age > LEFTOVER_AGE) {
                remove_copy(&entry.path());
            }
        }
    }

    fn new_directory(&self) -> io::Result<PathBuf> {
        let Some(root) = &self.root else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "the system names no cache directory",
            ));
        };
        create_private_directory(root)?;
        let mut failure = io::Error::other("no free name for the copy");
        for attempt in 0..NAME_ATTEMPTS {
            // @NOTE: every `RandomState` has keys of its own, so the name cannot be guessed.
            let name = RandomState::new().hash_one((std::process::id(), attempt));
            let directory = root.join(format!("{name:016x}"));
            match create_new_directory(&directory) {
                Ok(()) => {
                    let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
                    made.push(directory.clone());
                    return Ok(directory);
                }
                Err(error) => failure = error,
            }
        }
        Err(failure)
    }
}

/// Fails when it exists. On Windows the user's profile already keeps others out.
#[cfg(not(unix))]
fn create_new_directory(directory: &Path) -> io::Result<()> {
    fs::create_dir(directory)
}

#[cfg(unix)]
fn create_new_directory(directory: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;

    fs::DirBuilder::new().mode(0o700).create(directory)
}

#[cfg(unix)]
fn make_read_only(_path: &Path) -> io::Result<()> {
    // @NOTE: the mode it was created with already says so.
    Ok(())
}

#[cfg(not(unix))]
fn make_read_only(path: &Path) -> io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions)
}

/// Deletes one copy and its directory; what cannot be deleted stays.
fn remove_copy(directory: &Path) {
    // @NOTE: Windows refuses to delete a read-only file on some file systems.
    #[cfg(not(unix))]
    #[allow(clippy::permissions_set_readonly_false)]
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        if let Ok(metadata) = entry.metadata() {
            let mut permissions = metadata.permissions();
            permissions.set_readonly(false);
            fs::set_permissions(entry.path(), permissions).ok();
        }
    }
    fs::remove_dir_all(directory).ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(directory: &tempfile::TempDir) -> OpenedFiles {
        OpenedFiles::new(Some(directory.path().join("opened")))
    }

    #[test]
    fn a_copy_is_read_only_and_gone_at_quit() {
        let directory = tempfile::tempdir().unwrap();
        let files = opened(&directory);

        let path = files.write("orders_x_1", OpenAs::Text, b"abc").unwrap();

        assert_eq!(path.file_name().unwrap(), "orders_x_1.txt");
        assert_eq!(fs::read(&path).unwrap(), b"abc");
        assert!(fs::metadata(&path).unwrap().permissions().readonly());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o400);
            assert_eq!(mode(path.parent().unwrap()), 0o700);
        }
        files.remove_made();
        assert!(!path.parent().unwrap().exists());
    }

    #[test]
    fn a_name_that_leads_elsewhere_stays_inside() {
        let directory = tempfile::tempdir().unwrap();
        let files = opened(&directory);

        for name in ["../x", "CON", "a/../../b"] {
            let path = files.write(name, OpenAs::Pdf, b"x").unwrap();

            let copy = path.parent().unwrap();
            assert_eq!(copy.parent().unwrap(), directory.path().join("opened"));
            assert_ne!(path.file_stem().unwrap().to_ascii_lowercase(), "con");
        }
        files.remove_made();
    }

    #[test]
    fn leftovers_go_once_they_are_a_day_old() {
        let directory = tempfile::tempdir().unwrap();
        let crashed = opened(&directory);
        let path = crashed.write("old", OpenAs::Text, b"x").unwrap();
        let next = opened(&directory);

        next.remove_leftovers(SystemTime::now());
        assert!(path.exists());

        next.remove_leftovers(SystemTime::now() + LEFTOVER_AGE + Duration::from_secs(60));
        assert!(!path.parent().unwrap().exists());
    }

    #[test]
    fn without_a_directory_nothing_is_written() {
        assert!(
            OpenedFiles::new(None)
                .write("a", OpenAs::Text, b"x")
                .is_err()
        );
    }
}
