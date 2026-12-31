//! The Core is the only writer of the TOML config file (docs/PROJECT.md 5.2). Every change
//! takes the file's lock, reads it again, changes only what it concerns and writes it, so
//! comments, unknown keys, hand edits and another instance's changes are kept.

mod decode;
mod edit;
mod layout;
mod lock;
mod previous;
mod share;
mod ssh;
#[cfg(test)]
mod ssh_tests;

#[cfg(test)]
mod tests;

use dbased_commands::CoreSentence;
use std::path::{Path, PathBuf};

use dbased_commands::{
    ConnectionId, ConnectionSettings, FileValue, FolderId, FolderSummary, LIMITS_TABLE, LimitKey,
    Limits, SettingValue, SettingsTable,
};
use etcetera::BaseStrategy;
use toml_edit::{DocumentMut, Value};

use self::decode::{Contents, decode};
use self::lock::ConfigLock;
use crate::CoreError;
use crate::files::{Access, replace_atomically};

pub(crate) use self::share::{Import, ImportOrder, SecretsToForget, Written};

const SESSION: &str = "session";
const RESTORE: &str = "restore";
const HISTORY: &str = "history";
const KEEP: &str = "keep";
/// Where earlier versions kept the theme choice.
const LEGACY_THEME_FILE: &str = "theme";

/// One `[[connections]]` entry of the config file. Never holds a password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredConnection {
    pub id: ConnectionId,
    pub settings: ConnectionSettings,
    pub password_saved: bool,
    pub ssh_secret_saved: bool,
    /// `None` is the root.
    pub folder: Option<FolderId>,
}

/// The folders and connections of the file, both in display order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub folders: Vec<FolderSummary>,
    pub connections: Vec<StoredConnection>,
}

/// A connection as the dialog saves it.
#[derive(Debug, Clone)]
pub struct ConnectionChange {
    /// `None` creates one.
    pub id: Option<ConnectionId>,
    pub settings: ConnectionSettings,
    pub password_saved: bool,
    pub ssh_secret_saved: bool,
    /// Used only for a new connection.
    pub folder: Option<FolderId>,
    /// The highest id the caller knows, which a new id must pass even if the file lost it.
    pub highest_known_id: u64,
}

/// The path is injected, so tests never touch the user's file.
#[derive(Debug, Clone)]
pub struct ConnectionStore {
    path: PathBuf,
}

impl ConnectionStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// `<config dir>/dbased/config.toml` (XDG on Linux).
    pub fn default_path() -> Result<PathBuf, CoreError> {
        let strategy = etcetera::choose_base_strategy().map_err(|error| {
            CoreError::Storage(format!(
                "{}{error}",
                CoreSentence::NoConfigDirectory.english()
            ))
        })?;
        Ok(strategy.config_dir().join("dbased").join("config.toml"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// DBased's own `known_hosts`, beside the config file and in OpenSSH's format.
    pub fn known_hosts_path(&self) -> PathBuf {
        self.path.with_file_name("known_hosts")
    }

    /// A missing file is empty; an unreadable, malformed or zero-length one is an error.
    pub fn load(&self) -> Result<Snapshot, CoreError> {
        Ok(decode(&self.read()?)?.into_snapshot())
    }

    /// `before_write` gets the id once it is allocated, while the file is still locked; when it
    /// fails, the file is left as it was.
    pub fn save_connection(
        &self,
        change: &ConnectionChange,
        before_write: impl FnOnce(ConnectionId) -> Result<(), CoreError>,
    ) -> Result<(ConnectionId, Snapshot), CoreError> {
        self.change(|document, contents| {
            let id = layout::save_connection(document, contents, change)?;
            before_write(id)?;
            Ok(id)
        })
    }

    pub fn delete_connection(&self, id: ConnectionId) -> Result<Snapshot, CoreError> {
        self.arrange(|document, contents| layout::delete_connection(document, contents, id))
    }

    /// `id: None` creates a folder, last.
    pub fn save_folder(&self, id: Option<FolderId>, name: &str) -> Result<Snapshot, CoreError> {
        self.arrange(|document, contents| layout::save_folder(document, contents, id, name))
    }

    /// Its connections move to the end of the root.
    pub fn delete_folder(&self, id: FolderId) -> Result<Snapshot, CoreError> {
        self.arrange(|document, contents| layout::delete_folder(document, contents, id))
    }

    pub fn move_folder(
        &self,
        id: FolderId,
        before: Option<FolderId>,
    ) -> Result<Snapshot, CoreError> {
        self.arrange(|document, contents| layout::move_folder(document, contents, id, before))
    }

    pub fn move_connection(
        &self,
        id: ConnectionId,
        folder: Option<FolderId>,
        before: Option<ConnectionId>,
    ) -> Result<Snapshot, CoreError> {
        self.arrange(|document, contents| {
            layout::move_connection(document, contents, id, folder, before)
        })
    }

    pub fn save_setting(
        &self,
        table: SettingsTable,
        key: &str,
        value: SettingValue,
    ) -> Result<(), CoreError> {
        let value: Value = match value {
            SettingValue::Text(text) => text.into(),
            SettingValue::Integer(number) => number.into(),
            SettingValue::Boolean(flag) => flag.into(),
        };
        self.edit(|document| edit::put_in_table(document, table.name(), key, value))
    }

    /// `[limits]`, the defaults where the file says nothing valid or cannot be read.
    pub fn limits(&self) -> Limits {
        let document = self
            .read()
            .ok()
            .and_then(|text| text.parse::<DocumentMut>().ok());
        let table = document
            .as_ref()
            .and_then(|document| document.get(LIMITS_TABLE)?.as_table_like());
        let (limits, _) = Limits::read(|name| match table.and_then(|table| table.get(name)) {
            None => FileValue::Missing,
            Some(item) => item
                .as_integer()
                .map_or(FileValue::Other, FileValue::Integer),
        });
        limits
    }

    /// Writes the values that changed. A default is left out of the file.
    pub fn save_limits(&self, changes: &[(LimitKey, u64)]) -> Result<(), CoreError> {
        self.edit(|document| {
            for (key, value) in changes {
                let spec = key.spec();
                if *value == spec.default {
                    edit::remove_from_table(document, LIMITS_TABLE, spec.name);
                    continue;
                }
                let number = i64::try_from(*value)
                    .map_err(|_| CoreError::Storage(format!("{value} is too large")))?;
                edit::put_in_table(document, LIMITS_TABLE, spec.name, number.into())?;
            }
            Ok(())
        })
    }

    /// `[session] restore`, true unless the file says otherwise (docs/PROJECT.md 18.6).
    pub fn restores_session(&self) -> bool {
        let document = self
            .read()
            .ok()
            .and_then(|text| text.parse::<DocumentMut>().ok());
        document
            .as_ref()
            .and_then(|document| document.get(SESSION)?.get(RESTORE)?.as_bool())
            .unwrap_or(true)
    }

    pub fn set_session_restore(&self, restore: bool) -> Result<(), CoreError> {
        self.edit(|document| edit::put_in_table(document, SESSION, RESTORE, restore.into()))
    }

    /// `[history] keep`, true unless the file says otherwise (docs/PROJECT.md 20.5). `None`
    /// when the file cannot be read, so the caller keeps the value it last saw.
    pub fn keeps_history(&self) -> Option<bool> {
        let document = self.read().ok()?.parse::<DocumentMut>().ok()?;
        let keep = document
            .get(HISTORY)
            .and_then(|table| table.get(KEEP)?.as_bool());
        Some(keep.unwrap_or(true))
    }

    pub fn set_history_keep(&self, keep: bool) -> Result<(), CoreError> {
        self.edit(|document| edit::put_in_table(document, HISTORY, KEEP, keep.into()))
    }

    /// Moves the earlier `theme` file into `[appearance]`. The old file goes only once the
    /// choice is safe in the new one.
    pub fn migrate_theme(&self) -> Result<(), CoreError> {
        let legacy = self.path.with_file_name(LEGACY_THEME_FILE);
        let Ok(saved) = std::fs::read_to_string(&legacy) else {
            return Ok(());
        };
        let theme = saved.trim();
        if !["light", "dark", "system"].contains(&theme) {
            return Ok(());
        }
        let appearance = SettingsTable::Appearance.name();
        let moved = self.edit(|document| {
            let chosen = document
                .get(appearance)
                .and_then(|table| table.get("theme"));
            if chosen.is_some() {
                return Ok(false);
            }
            edit::put_in_table(document, appearance, "theme", theme.into())?;
            Ok(true)
        })?;
        if moved {
            std::fs::remove_file(legacy).ok();
        }
        Ok(())
    }

    /// A change of folders or places that answers with the new lists.
    fn arrange(
        &self,
        change: impl FnOnce(&mut DocumentMut, &Contents) -> Result<(), CoreError>,
    ) -> Result<Snapshot, CoreError> {
        self.change(change).map(|((), snapshot)| snapshot)
    }

    /// A change of connections or folders: what is in the file must be understood before and
    /// after, or nothing is written.
    fn change<T>(
        &self,
        change: impl FnOnce(&mut DocumentMut, &Contents) -> Result<T, CoreError>,
    ) -> Result<(T, Snapshot), CoreError> {
        self.edit(|document| {
            let contents = decode(&document.to_string())?;
            let value = change(document, &contents)?;
            let changed = decode(&document.to_string())?;
            Ok((value, changed.into_snapshot()))
        })
    }

    /// Locks, reads, edits and writes. An invalid file is never overwritten.
    fn edit<T>(
        &self,
        change: impl FnOnce(&mut DocumentMut) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let target = self.target();
        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)
            .map_err(|error| storage_error(CoreSentence::ConfigDirectory, &error))?;
        let _lock = ConfigLock::acquire(&target.with_file_name("config.lock"))?;
        let mut document = self.read()?.parse::<DocumentMut>().map_err(|error| {
            CoreError::Storage(format!("{}{error}", CoreSentence::ConfigInvalid.english()))
        })?;
        let before = document.to_string();
        let value = change(&mut document)?;
        let after = document.to_string();
        if after == before {
            return Ok(value);
        }
        // @NOTE: an empty file reads as damaged, so none is ever written.
        let after = if after.is_empty() {
            "connections = []\n".to_owned()
        } else {
            after
        };
        replace_atomically(&target, after.as_bytes(), Access::Unchanged)
            .map_err(|error| storage_error(CoreSentence::ConfigWrite, &error))?;
        Ok(value)
    }

    // @NOTE: renaming over a symbolic link would replace the link, not the file it points to.
    fn target(&self) -> PathBuf {
        std::fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone())
    }

    fn read(&self) -> Result<String, CoreError> {
        match std::fs::read_to_string(&self.path) {
            // @NOTE: DBased never writes an empty file, so this is a lost write; taking it for
            // "no connections" would hide that.
            Ok(text) if text.is_empty() => Err(CoreError::Storage(
                CoreSentence::ConfigEmpty.english().to_owned(),
            )),
            Ok(text) => Ok(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(storage_error(CoreSentence::ConfigRead, &error)),
        }
    }
}

fn storage_error(failure: CoreSentence, error: &std::io::Error) -> CoreError {
    CoreError::Storage(format!("{}{error}", failure.english()))
}
