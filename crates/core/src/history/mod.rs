//! The query history (docs/PROJECT.md 20.4): one SQLite file,
//! `<state dir>/dbased/history/history.db`, shared by every running copy of DBased. It is
//! opened only here, never as a connection of the user's.

mod damage;
#[cfg(test)]
mod delete_tests;
#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod parameter_tests;
mod queries;
mod schema;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::time::Duration;

use dbased_commands::{
    HistoryId, HistoryNotice, HistoryOutcome, HistoryPage, HistoryProblem, HistoryQuery,
    HistoryRows, LimitKey, Limits, SavedConnection, SavedParameter, StorageProblem,
};
use dbased_sql::{Dialect, may_hold_password};
use etcetera::BaseStrategy;
use sqlx::{Connection, SqliteConnection};

use crate::CoreError;

const FILE_NAME: &str = "history.db";
/// Writes between two passes of the limits.
const TRIM_EVERY: u32 = 100;

/// `<state dir>/dbased/history`, beside the saved session.
pub fn default_directory() -> Result<PathBuf, CoreError> {
    let strategy = etcetera::choose_base_strategy().map_err(|error| {
        let problem = HistoryProblem::Storage(StorageProblem::NoDirectory);
        failure(problem, format!("no state directory: {error}"))
    })?;
    let state = strategy.state_dir().unwrap_or_else(|| strategy.cache_dir());
    Ok(state.join("dbased").join("history"))
}

/// One run that has ended. `Debug` is not derived: it holds SQL.
pub struct NewRun {
    pub sql: String,
    pub dialect: Dialect,
    /// When it started, in milliseconds since 1970, UTC.
    pub ran_at_ms: i64,
    pub connection: SavedConnection,
    pub database: Option<String>,
    pub statements: u32,
    pub elapsed: Duration,
    pub rows: Option<HistoryRows>,
    pub outcome: HistoryOutcome,
    /// The values of the run; a secret one has its name alone.
    pub parameters: Vec<SavedParameter>,
}

impl NewRun {
    /// Long texts are left out whole, never cut, and so is what seems to hold a password.
    fn is_recordable(&self, text_bytes: usize) -> bool {
        self.bytes() <= text_bytes && !may_hold_password(&self.sql, self.dialect)
    }

    /// What the entry takes: its text and its values.
    fn bytes(&self) -> usize {
        let values: usize = self.parameters.iter().map(SavedParameter::bytes).sum();
        self.sql.len() + values
    }
}

/// What is kept (docs/PROJECT.md 20.5, Part 24): the oldest go first, and a longer text is
/// never written.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Retention {
    pub(crate) age: Duration,
    pub(crate) entries: u32,
    pub(crate) sql_bytes: u64,
    pub(crate) text_bytes: usize,
}

impl From<&Limits> for Retention {
    fn from(limits: &Limits) -> Self {
        let entries = limits.get(LimitKey::HistoryEntries);
        Self {
            age: limits.history_age(),
            entries: u32::try_from(entries).unwrap_or(u32::MAX),
            sql_bytes: limits.history_bytes(),
            text_bytes: limits.history_entry_bytes(),
        }
    }
}

impl Default for Retention {
    fn default() -> Self {
        Self::from(&Limits::default())
    }
}

// @NOTE: a macro, as a function cannot lend the connection to an async closure that must be
// `Send`. A damaged file is replaced and the work done once more on the new one.
macro_rules! on_history {
    ($store:ident, $connection:ident => $work:expr) => {{
        let $connection = $store.connection().await?;
        match $work.await {
            Err(error) if $store.replace_if_damaged(&error).await => {
                let $connection = $store.connection().await?;
                $work.await
            }
            outcome => outcome,
        }
    }};
}

/// The only user of the file in this process. It opens it at its first job.
pub struct HistoryStore {
    /// `None` when the system names no directory for state.
    directory: Option<PathBuf>,
    connection: Option<SqliteConnection>,
    retention: Retention,
    writes_until_trim: u32,
    /// Deleted text may still be in the write-ahead log.
    checkpoint_due: bool,
    /// Why the file is not opened again in this run.
    refused: Option<HistoryProblem>,
    /// A damaged file is replaced once per run of the app.
    has_replaced: bool,
    broken: Option<PathBuf>,
    not_saved: Option<HistoryProblem>,
}

impl HistoryStore {
    pub fn new(directory: Option<PathBuf>) -> Self {
        Self {
            directory,
            connection: None,
            retention: Retention::default(),
            writes_until_trim: 0,
            checkpoint_due: false,
            refused: None,
            has_replaced: false,
            broken: None,
            not_saved: None,
        }
    }

    pub(crate) fn with_retention(mut self, retention: Retention) -> Self {
        self.retention = retention;
        self
    }

    /// Applies from the next write on.
    pub(crate) fn retain(&mut self, retention: Retention) {
        self.retention = retention;
    }

    /// How many entries `retention` would remove.
    pub(crate) async fn count_over(&mut self, retention: Retention) -> Result<u64, CoreError> {
        if !self.has_file()? {
            return Ok(0);
        }
        on_history!(self, connection => queries::count_over(connection, retention))
    }

    /// Removes now what is over the limits, without waiting for a write.
    pub(crate) async fn trim(&mut self) -> Result<(), CoreError> {
        if !self.has_file()? {
            return Ok(());
        }
        let retention = self.retention;
        let removed = on_history!(self, connection => queries::trim(connection, retention))?;
        self.checkpoint_due |= removed > 0;
        if self.checkpoint_due {
            self.checkpoint().await;
        }
        Ok(())
    }

    pub(crate) fn has_directory(&self) -> bool {
        self.directory.is_some()
    }

    /// Some run never reached the store.
    pub(crate) fn mark_lost(&mut self) {
        self.not_saved = Some(HistoryProblem::Busy);
    }

    /// Writes the runs in one transaction, leaving out those the history never keeps.
    pub async fn record(&mut self, mut runs: Vec<NewRun>) -> Result<(), CoreError> {
        let text_bytes = self.retention.text_bytes;
        runs.retain(|run| run.is_recordable(text_bytes));
        if runs.is_empty() {
            return Ok(());
        }
        let outcome = self.write(&runs).await;
        self.not_saved = match &outcome {
            Ok(()) => None,
            Err(CoreError::HistoryStorage { problem, .. }) => Some(*problem),
            Err(_) => Some(HistoryProblem::Storage(StorageProblem::Other {
                code: None,
            })),
        };
        outcome
    }

    async fn write(&mut self, runs: &[NewRun]) -> Result<(), CoreError> {
        let trim = (self.writes_until_trim == 0).then_some(self.retention);
        let removed = on_history!(self, connection => queries::write(connection, runs, trim))?;
        self.writes_until_trim = match trim {
            Some(_) => TRIM_EVERY - 1,
            None => self.writes_until_trim - 1,
        };
        self.checkpoint_due |= removed > 0;
        if self.checkpoint_due {
            self.checkpoint().await;
        }
        Ok(())
    }

    pub async fn search(&mut self, query: &HistoryQuery) -> Result<HistoryPage, CoreError> {
        let mut page = on_history!(self, connection => queries::page(connection, query))?;
        let replaced = || {
            let broken = self.broken.clone()?;
            Some(HistoryNotice::Replaced { broken })
        };
        page.notice = self
            .not_saved
            .map(HistoryNotice::NotSaved)
            .or_else(replaced);
        Ok(page)
    }

    /// An unknown id is not an error.
    pub async fn delete(&mut self, id: HistoryId) -> Result<(), CoreError> {
        if !self.has_file()? {
            return Ok(());
        }
        on_history!(self, connection => queries::delete(connection, id))?;
        self.checkpoint().await;
        Ok(())
    }

    /// Every entry and every damaged file kept aside; no byte of their text stays.
    pub async fn clear(&mut self) -> Result<(), CoreError> {
        let emptied = self.empty_file().await;
        // @NOTE: after the file, which may have just been moved aside as damaged.
        let removed = self.remove_broken_files();
        emptied.and(removed)
    }

    async fn empty_file(&mut self) -> Result<(), CoreError> {
        if !self.has_file()? {
            return Ok(());
        }
        on_history!(self, connection => queries::clear(connection))?;
        self.not_saved = None;
        self.checkpoint().await;
        Ok(())
    }

    /// Entries of a renamed connection take the new name, so they still match it.
    pub async fn rename(&mut self, renamed: &SavedConnection, new: &str) -> Result<(), CoreError> {
        if !self.has_file()? {
            return Ok(());
        }
        on_history!(self, connection => queries::rename(connection, renamed, new))
    }

    pub async fn close(&mut self) {
        if self.checkpoint_due {
            self.checkpoint().await;
        }
        if let Some(connection) = self.connection.take() {
            connection.close().await.ok();
        }
    }

    /// Empties the write-ahead log. While another copy reads it cannot, and stays due.
    async fn checkpoint(&mut self) {
        let Some(connection) = self.connection.as_mut() else {
            return;
        };
        self.checkpoint_due = !queries::checkpoint(connection).await.unwrap_or(false);
    }

    /// Whether there is anything to change; deleting never creates the file.
    fn has_file(&self) -> Result<bool, CoreError> {
        Ok(self.directory()?.join(FILE_NAME).exists())
    }

    fn directory(&self) -> Result<&PathBuf, CoreError> {
        self.directory.as_ref().ok_or_else(|| {
            let problem = HistoryProblem::Storage(StorageProblem::NoDirectory);
            failure(problem, "the history has no directory".to_owned())
        })
    }

    async fn connection(&mut self) -> Result<&mut SqliteConnection, CoreError> {
        if let Some(problem) = self.refused {
            return Err(failure(problem, "the history is not used".to_owned()));
        }
        if self.connection.is_none() {
            let path = self.directory()?.join(FILE_NAME);
            let opened = match schema::open(&path).await {
                Err(error) if self.replace_if_damaged(&error).await => schema::open(&path).await,
                opened => opened,
            };
            if let Err(CoreError::HistoryStorage {
                problem: HistoryProblem::NewerVersion,
                ..
            }) = &opened
            {
                self.refused = Some(HistoryProblem::NewerVersion);
            }
            self.connection = Some(opened?);
        }
        self.connection
            .as_mut()
            .ok_or_else(|| CoreError::Internal("the history is not open".to_owned()))
    }
}

fn failure(problem: HistoryProblem, context: String) -> CoreError {
    CoreError::HistoryStorage { problem, context }
}
