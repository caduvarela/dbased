//! The saved session (docs/PROJECT.md 18): one text file per editor tab and one JSON list, in a
//! numbered directory that the running instance keeps locked. Nothing is read or written
//! anywhere else.
//!
//! ```text
//! <state dir>/dbased/session/1/{lock, session.json, tabs/<id>.sql}
//! ```

mod directory;
mod format;
mod read;
mod takeover;

#[cfg(test)]
mod pane_tests;
#[cfg(test)]
mod parameter_tests;
#[cfg(test)]
mod tests;

use dbased_commands::CoreSentence;
use std::path::{Path, PathBuf};

use dbased_commands::{RestoredSession, SavedText, SessionLayout, SessionNotice, StorageProblem};
use etcetera::BaseStrategy;

use self::directory::SessionDirectory;
use self::read::{Access, Found};
use crate::CoreError;

/// Far more instances than anyone runs; it only stops a broken disk from looping.
const MOST_DIRECTORIES: u32 = 1000;

pub struct SessionStore {
    root: PathBuf,
    saving: bool,
    directory: Option<SessionDirectory>,
    /// Why there is no directory to save into.
    problem: Option<StorageProblem>,
}

/// `<state dir>/dbased/session`: `$XDG_STATE_HOME` or `~/.local/state`, and `%LOCALAPPDATA%` on
/// Windows.
pub fn default_directory() -> Result<PathBuf, CoreError> {
    let strategy = etcetera::choose_base_strategy().map_err(|error| CoreError::SessionStorage {
        problem: StorageProblem::NoDirectory,
        context: format!("no state directory: {error}"),
    })?;
    let state = strategy.state_dir().unwrap_or_else(|| strategy.cache_dir());
    Ok(state.join("dbased").join("session"))
}

/// Reads the last session. Never fails: every problem is a notice. `restore` is the
/// `[session] restore` setting; without it nothing is read or deleted.
pub fn open(root: impl Into<PathBuf>, restore: bool) -> (SessionStore, RestoredSession) {
    let mut store = SessionStore {
        root: root.into(),
        saving: restore,
        directory: None,
        problem: None,
    };
    let mut restored = RestoredSession {
        saving: restore,
        ..RestoredSession::default()
    };
    if !restore {
        return (store, restored);
    }
    match claim_own(&store.root, &mut restored.notices) {
        Ok((mut directory, found)) => {
            takeover::restore(&store.root, &mut directory, found, &mut restored);
            store.directory = Some(directory);
        }
        Err(error) => {
            let problem = problem(&error);
            store.problem = Some(problem);
            restored.notices.push(SessionNotice::NotSaving { problem });
            // @NOTE: what can still be read is shown, or it would look like lost work.
            takeover::view(&store.root, &mut restored);
        }
    }
    (store, restored)
}

/// The first directory nobody else holds and that can be read.
fn claim_own(
    root: &Path,
    notices: &mut Vec<SessionNotice>,
) -> Result<(SessionDirectory, Found), CoreError> {
    for number in 1..=MOST_DIRECTORIES {
        let path = root.join(number.to_string());
        let Some(mut directory) = SessionDirectory::claim(&path)? else {
            continue;
        };
        match read::read(&mut directory, Access::Claimed) {
            Ok(found) => return Ok((directory, found)),
            Err(untouched) => notices.push(SessionNotice::LeftUntouched { path: untouched }),
        }
    }
    Err(no_free_directory())
}

impl SessionStore {
    /// Writes the changed texts, then the list, then removes what the list no longer names.
    pub fn save(&mut self, layout: &SessionLayout, texts: &[SavedText]) -> Result<(), CoreError> {
        if !self.saving {
            return Err(CoreError::Configuration(
                CoreSentence::SessionSavingOff.english().to_owned(),
            ));
        }
        let directory = self
            .directory
            .as_mut()
            .ok_or_else(|| CoreError::SessionStorage {
                problem: self.problem.unwrap_or(StorageProblem::NoDirectory),
                context: "the session has no directory".to_owned(),
            })?;
        directory.save(layout, texts)
    }

    /// Turning it off deletes the saved files of this directory and of those nobody holds.
    pub fn set_saving(&mut self, enabled: bool) -> Result<(), CoreError> {
        self.saving = enabled;
        if !enabled {
            return self.delete_saved_files();
        }
        if self.directory.is_none() {
            self.directory = Some(claim_empty(&self.root)?);
        }
        Ok(())
    }

    fn delete_saved_files(&mut self) -> Result<(), CoreError> {
        let own = self.directory.as_ref().map(|directory| directory.path());
        for path in takeover::numbered_directories(&self.root) {
            if own == Some(path.as_path()) {
                continue;
            }
            if let Some(mut other) = SessionDirectory::claim(&path)? {
                other.delete_saved_files()?;
            }
        }
        if let Some(directory) = &mut self.directory {
            directory.delete_saved_files()?;
        }
        Ok(())
    }
}

/// The typed reason of a failure to reach the session's files.
pub(crate) fn problem(error: &CoreError) -> StorageProblem {
    match error {
        CoreError::SessionStorage { problem, .. } => *problem,
        _ => StorageProblem::Other { code: None },
    }
}

fn no_free_directory() -> CoreError {
    CoreError::SessionStorage {
        problem: StorageProblem::Other { code: None },
        context: "no session directory is free".to_owned(),
    }
}

// @NOTE: whatever an earlier run left is for the next start to take over, not to overwrite.
fn claim_empty(root: &Path) -> Result<SessionDirectory, CoreError> {
    for number in 1..=MOST_DIRECTORIES {
        let path = root.join(number.to_string());
        if let Some(directory) = SessionDirectory::claim(&path)?
            && directory.is_empty()
        {
            return Ok(directory);
        }
    }
    Err(no_free_directory())
}
