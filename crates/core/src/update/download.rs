//! Fetching the files of a release into a new directory of the user's cache.

use std::collections::hash_map::RandomState;
use std::fs::{self, OpenOptions};
use std::hash::BuildHasher as _;
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use dbased_commands::UpdateProblem;
use tokio_util::sync::CancellationToken;
use ureq::Agent;

use super::{Source, check};
use crate::files::{create_private_directory, owner_only};

const DIRECTORY_PREFIX: &str = "download-";
const NAME_ATTEMPTS: u32 = 4;
const CHUNK: usize = 64 * 1024;
/// How many progress reports a download makes at most.
const PROGRESS_STEPS: u64 = 100;

/// A directory of its own for one download, removed unless it is kept.
pub(super) struct NewDirectory {
    path: PathBuf,
    kept: bool,
}

impl NewDirectory {
    pub(super) fn create(root: &Path) -> Result<Self, UpdateProblem> {
        create_private_directory(root).map_err(|_| UpdateProblem::Storage)?;
        make_private(root)?;
        for attempt in 0..NAME_ATTEMPTS {
            // @NOTE: every `RandomState` has keys of its own, so the name cannot be guessed.
            let number = RandomState::new().hash_one((std::process::id(), attempt));
            let path = root.join(format!("{DIRECTORY_PREFIX}{number:016x}"));
            // @NOTE: fails when it exists, so nothing put there before is ever used.
            if create_new_directory(&path).is_ok() {
                return Ok(Self { path, kept: false });
            }
        }
        Err(UpdateProblem::Storage)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn keep(mut self) -> PathBuf {
        self.kept = true;
        std::mem::take(&mut self.path)
    }
}

impl Drop for NewDirectory {
    fn drop(&mut self) {
        if !self.kept {
            remove(&self.path);
        }
    }
}

// @NOTE: also fails on a directory that belongs to somebody else.
#[cfg(unix)]
fn make_private(directory: &Path) -> Result<(), UpdateProblem> {
    use std::os::unix::fs::PermissionsExt as _;

    fs::set_permissions(directory, fs::Permissions::from_mode(0o700))
        .map_err(|_| UpdateProblem::Storage)
}

/// On Windows the user's profile already keeps others out.
#[cfg(not(unix))]
fn make_private(_directory: &Path) -> Result<(), UpdateProblem> {
    Ok(())
}

#[cfg(unix)]
fn create_new_directory(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;

    fs::DirBuilder::new().mode(0o700).create(path)
}

#[cfg(not(unix))]
fn create_new_directory(path: &Path) -> std::io::Result<()> {
    fs::create_dir(path)
}

/// What cannot be deleted, such as a running installer on Windows, stays for a later start.
pub(super) fn remove(directory: &Path) {
    fs::remove_dir_all(directory).ok();
}

// @NOTE: a recent one may be the download of another window of DBased.
pub(super) fn remove_leftovers(root: &Path, now: SystemTime, older_than: Duration) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(DIRECTORY_PREFIX));
        // @NOTE: a link is not followed, so nothing outside the directory is touched.
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let age = metadata
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok());
        if ours && metadata.is_dir() && age.is_some_and(|age| age > older_than) {
            remove(&entry.path());
        }
    }
}

/// The sums or their signature, kept in memory. One above `limit` cannot be ours.
pub(super) fn small_file(
    source: &Source,
    agent: &Agent,
    url: &str,
    limit: u64,
) -> Result<Vec<u8>, UpdateProblem> {
    let response = source.get(agent, url, None)?;
    check::refusal(&response)?;
    let mut bytes = Vec::new();
    let mut reader = response.into_body().into_reader().take(limit + 1);
    reader
        .read_to_end(&mut bytes)
        .map_err(|_| UpdateProblem::Unreachable)?;
    if bytes.len() as u64 > limit {
        return Err(UpdateProblem::NotVerified);
    }
    Ok(bytes)
}

pub(super) struct FileRequest<'a> {
    pub(super) url: &'a str,
    /// What the release announced; not a byte more is written.
    pub(super) size: u64,
    pub(super) target: &'a Path,
}

impl FileRequest<'_> {
    pub(super) fn fetch(
        &self,
        source: &Source,
        agent: &Agent,
        token: &CancellationToken,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), UpdateProblem> {
        if token.is_cancelled() {
            return Err(UpdateProblem::Cancelled);
        }
        let response = source.get(agent, self.url, None)?;
        check::refusal(&response)?;
        self.write(response.into_body().into_reader(), token, progress)
    }

    fn write(
        &self,
        mut reader: impl Read,
        token: &CancellationToken,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), UpdateProblem> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = owner_only(&mut options)
            .open(self.target)
            .map_err(|_| UpdateProblem::Storage)?;
        let step = (self.size / PROGRESS_STEPS).max(1);
        let mut chunk = vec![0; CHUNK];
        let mut received = 0u64;
        let mut reported = 0;
        loop {
            if token.is_cancelled() {
                return Err(UpdateProblem::Cancelled);
            }
            let read = reader
                .read(&mut chunk)
                .map_err(|_| UpdateProblem::Unreachable)?;
            if read == 0 {
                break;
            }
            received += read as u64;
            if received > self.size {
                return Err(UpdateProblem::NotVerified);
            }
            file.write_all(&chunk[..read])
                .map_err(|_| UpdateProblem::Storage)?;
            if received - reported >= step || received == self.size {
                reported = received;
                progress(received, self.size);
            }
        }
        if received != self.size {
            return Err(UpdateProblem::NotVerified);
        }
        file.sync_all().map_err(|_| UpdateProblem::Storage)
    }
}
