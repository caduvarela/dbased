//! One numbered session directory, held under its lock, and the writes into it.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dbased_commands::{SavedText, SessionLayout};

use super::format;
use crate::CoreError;
use crate::files::{
    Access, create_private_directory, owner_only, replace_atomically, storage_problem,
};

const LIST: &str = "session.json";
const TEXTS: &str = "tabs";
const TEXT_SUFFIX: &str = ".sql";

pub(super) struct SessionDirectory {
    path: PathBuf,
    /// The ids whose text file this instance knows about, and so may delete.
    pub(super) known: BTreeSet<u64>,
    /// `None` only when viewing a directory that never had a lock file.
    lock: Option<File>,
}

/// One write of a save. A crash may come between any two.
pub(super) enum Step {
    Text { tab: u64, text: Arc<str> },
    List(Vec<u8>),
    Remove { tab: u64 },
}

impl SessionDirectory {
    /// `None` when another instance holds it.
    pub(super) fn claim(path: &Path) -> Result<Option<Self>, CoreError> {
        create_private_directory(&path.join(TEXTS))
            .map_err(|error| storage_error("cannot create the session directory", &error))?;
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(false);
        let lock = owner_only(&mut options)
            .open(path.join("lock"))
            .map_err(|error| storage_error("cannot open the session lock", &error))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(error)) if error.kind() == ErrorKind::Unsupported => {
                eprintln!("this disk has no file locks: two instances are not protected");
            }
            Err(TryLockError::Error(error)) => {
                return Err(storage_error("cannot lock the session", &error));
            }
        }
        Ok(Some(Self {
            path: path.to_path_buf(),
            known: BTreeSet::new(),
            lock: Some(lock),
        }))
    }

    /// A directory to read and never write, for when it cannot be claimed. `None` when
    /// another instance holds it.
    pub(super) fn view(path: &Path) -> Option<Self> {
        let lock = File::open(path.join("lock")).ok();
        let is_held = lock
            .as_ref()
            .is_some_and(|lock| matches!(lock.try_lock(), Err(TryLockError::WouldBlock)));
        if is_held {
            return None;
        }
        Some(Self {
            path: path.to_path_buf(),
            known: BTreeSet::new(),
            lock,
        })
    }

    #[cfg(test)]
    pub(super) fn lock_copy(&self) -> File {
        self.lock.as_ref().unwrap().try_clone().unwrap()
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn list_path(&self) -> PathBuf {
        self.path.join(LIST)
    }

    pub(super) fn text_path(&self, tab: u64) -> PathBuf {
        self.path.join(TEXTS).join(format!("{tab}{TEXT_SUFFIX}"))
    }

    /// The ids of the text files present.
    pub(super) fn text_ids(&self) -> std::io::Result<BTreeSet<u64>> {
        let mut ids = BTreeSet::new();
        for entry in fs::read_dir(self.path.join(TEXTS))? {
            let name = entry?.file_name();
            let id = name
                .to_str()
                .and_then(|name| name.strip_suffix(TEXT_SUFFIX))
                .and_then(|name| name.parse::<u64>().ok());
            ids.extend(id);
        }
        Ok(ids)
    }

    pub(super) fn is_empty(&self) -> bool {
        !self.list_path().exists() && self.text_ids().is_ok_and(|ids| ids.is_empty())
    }

    pub(super) fn save(
        &mut self,
        layout: &SessionLayout,
        texts: &[SavedText],
    ) -> Result<(), CoreError> {
        let (steps, complete) = self.steps(layout, texts)?;
        for step in steps {
            self.run(step)?;
        }
        complete
    }

    /// The writes of a save in the order that never loses a text: the texts, the list naming
    /// them, then the removals. A layout naming a text never sent still keeps the texts.
    pub(super) fn steps(
        &self,
        layout: &SessionLayout,
        texts: &[SavedText],
    ) -> Result<(Vec<Step>, Result<(), CoreError>), CoreError> {
        let mut steps: Vec<Step> = texts
            .iter()
            .map(|text| Step::Text {
                tab: text.tab.0,
                text: text.text.clone(),
            })
            .collect();
        let named: BTreeSet<u64> = layout.editors().map(|editor| editor.id.0).collect();
        let sent: BTreeSet<u64> = texts.iter().map(|text| text.tab.0).collect();
        let is_missing = named
            .iter()
            .any(|tab| !self.known.contains(tab) && !sent.contains(tab));
        if is_missing {
            let bug = "the layout names a text that was never sent".to_owned();
            return Ok((steps, Err(CoreError::Internal(bug))));
        }
        steps.push(Step::List(format::encode(layout)?));
        let unnamed = self.known.union(&sent).filter(|tab| !named.contains(tab));
        steps.extend(unnamed.map(|tab| Step::Remove { tab: *tab }));
        Ok((steps, Ok(())))
    }

    pub(super) fn run(&mut self, step: Step) -> Result<(), CoreError> {
        match step {
            Step::Text { tab, text } => {
                let path = self.text_path(tab);
                replace_atomically(&path, text.as_bytes(), Access::OwnerOnly)
                    .map_err(|error| storage_error("cannot save a tab's text", &error))?;
                self.known.insert(tab);
            }
            Step::List(list) => {
                replace_atomically(&self.list_path(), &list, Access::OwnerOnly)
                    .map_err(|error| storage_error("cannot save the session", &error))?;
            }
            // @NOTE: a text that cannot be removed stays known and is tried again; at worst it
            // returns as a recovered tab.
            Step::Remove { tab } => {
                if fs::remove_file(self.text_path(tab)).is_ok() {
                    self.known.remove(&tab);
                }
            }
        }
        Ok(())
    }

    /// Everything saved, unreadable copies included; the lock stays.
    pub(super) fn delete_saved_files(&mut self) -> Result<(), CoreError> {
        let delete = |directory: &Path, wanted: fn(&str) -> bool| -> std::io::Result<()> {
            for entry in fs::read_dir(directory)? {
                let entry = entry?;
                if entry.file_name().to_str().is_some_and(wanted) {
                    fs::remove_file(entry.path())?;
                }
            }
            Ok(())
        };
        delete(&self.path, |name| name.starts_with("session."))
            .and_then(|()| delete(&self.path.join(TEXTS), |_| true))
            .map_err(|error| storage_error("cannot delete the saved session", &error))?;
        self.known.clear();
        Ok(())
    }
}

impl Drop for SessionDirectory {
    fn drop(&mut self) {
        // @NOTE: a program being started at this moment has a copy of the open file, which would
        // keep the lock past the close and lose this session for the next start.
        if let Some(lock) = &self.lock {
            lock.unlock().ok();
        }
    }
}

pub(super) fn storage_error(context: &str, error: &std::io::Error) -> CoreError {
    CoreError::SessionStorage {
        problem: storage_problem(error),
        context: format!("{context}: {error}"),
    }
}
