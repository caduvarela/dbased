//! A damaged history file is kept under another name and a new one started, and the reasons
//! SQLite and the system give are told apart.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dbased_commands::HistoryProblem;

use super::{FILE_NAME, HistoryStore, failure, schema};
use crate::CoreError;
use crate::files::{storage_problem, with_suffix};

const BROKEN_PREFIX: &str = "history.broken-";
const SIDE_FILES: [&str; 2] = ["-wal", "-shm"];
/// How often, and how far apart, a rename refused by Windows is tried again.
const RENAME_TRIES: u32 = 20;
const RENAME_WAIT: Duration = Duration::from_millis(50);

impl HistoryStore {
    /// True when `error` says the file is damaged and the work may be tried again.
    pub(super) async fn replace_if_damaged(&mut self, error: &CoreError) -> bool {
        let is_damage = matches!(
            error,
            CoreError::HistoryStorage {
                problem: HistoryProblem::Damaged,
                ..
            }
        );
        if !is_damage || self.has_replaced {
            return false;
        }
        let Ok(path) = self.directory().map(|directory| directory.join(FILE_NAME)) else {
            return false;
        };
        if let Some(connection) = self.connection.take() {
            sqlx::Connection::close(connection).await.ok();
        }
        self.has_replaced = true;
        // @NOTE: another copy may have replaced it already; its new file must not be moved.
        if schema::is_sound(&path).await {
            return true;
        }
        match set_aside(&path).await {
            Ok(broken) => {
                eprintln!(
                    "the history was damaged and is kept as {}",
                    broken.display()
                );
                self.broken = Some(broken);
                true
            }
            Err(error) => {
                eprintln!("the damaged history cannot be renamed: {error}");
                self.refused = Some(HistoryProblem::Damaged);
                false
            }
        }
    }

    pub(super) fn remove_broken_files(&mut self) -> Result<(), CoreError> {
        let directory = self.directory()?;
        let removed = remove_matching(directory, BROKEN_PREFIX).map_err(|error| {
            let problem = HistoryProblem::Storage(storage_problem(&error));
            failure(problem, format!("cannot delete damaged history: {error}"))
        });
        if removed.is_ok() {
            self.broken = None;
        }
        removed
    }
}

fn remove_matching(directory: &Path, prefix: &str) -> io::Result<()> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_str().is_some_and(|name| name.starts_with(prefix)) {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Renames the file and what SQLite keeps beside it to `history.broken-<time>.db`.
pub(super) async fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let broken = path.with_file_name(format!("{BROKEN_PREFIX}{seconds}.db"));
    rename_once_free(path, &broken).await?;
    for suffix in SIDE_FILES {
        let side = with_suffix(path, suffix);
        // @NOTE: a log left behind would be read into the new file.
        if fs::rename(&side, with_suffix(&broken, suffix)).is_err() {
            fs::remove_file(&side).ok();
        }
    }
    Ok(broken)
}

/// Windows refuses to rename an open file, and a connection that failed to open lets go of it
/// only a moment later, on its own thread. Another copy of the app may keep it for longer.
async fn rename_once_free(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries_left = if cfg!(windows) { RENAME_TRIES } else { 0 };
    loop {
        match fs::rename(from, to) {
            Err(error) if tries_left > 0 && error.kind() != io::ErrorKind::NotFound => {
                tries_left -= 1;
                tokio::time::sleep(RENAME_WAIT).await;
            }
            renamed => return renamed,
        }
    }
}
