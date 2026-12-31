//! One copy of the config file from before the first start of a new version, to go back with
//! (docs/PROJECT.md 33.5).

use std::fs;
use std::io;

use super::ConnectionStore;
use crate::files::{Access, create_private_directory, replace_atomically, with_suffix};

/// Holds the version that last started here.
const VERSION_NAME: &str = "version";
const COPY_SUFFIX: &str = ".previous";

impl ConnectionStore {
    /// Copies the file to `config.toml.previous` when `version` starts here for the first
    /// time. Call it before anything writes the file.
    pub fn keep_copy_before(&self, version: &str) -> io::Result<()> {
        let marker = self.path().with_file_name(VERSION_NAME);
        let last = fs::read_to_string(&marker).unwrap_or_default();
        if last.trim() == version {
            return Ok(());
        }
        match fs::read(self.path()) {
            Ok(contents) => {
                let copy = with_suffix(self.path(), COPY_SUFFIX);
                replace_atomically(&copy, &contents, Access::OwnerOnly)?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        if let Some(directory) = marker.parent() {
            create_private_directory(directory)?;
        }
        replace_atomically(&marker, version.as_bytes(), Access::OwnerOnly)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn read(path: std::path::PathBuf) -> Option<String> {
        fs::read_to_string(path).ok()
    }

    #[test]
    fn the_file_is_copied_once_for_each_new_version() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConnectionStore::new(directory.path().join("config.toml"));
        let copy = directory.path().join("config.toml.previous");
        fs::write(store.path(), "before 0.4").unwrap();

        store.keep_copy_before("0.4.0").unwrap();
        fs::write(store.path(), "changed by 0.4").unwrap();
        store.keep_copy_before("0.4.0").unwrap();

        assert_eq!(read(copy.clone()).unwrap(), "before 0.4");
        store.keep_copy_before("0.4.1").unwrap();
        assert_eq!(read(copy).unwrap(), "changed by 0.4");
    }

    #[test]
    fn a_first_install_has_nothing_to_copy() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("dbased");
        let store = ConnectionStore::new(folder.join("config.toml"));

        store.keep_copy_before("0.4.0").unwrap();
        fs::write(store.path(), "written by 0.4").unwrap();
        store.keep_copy_before("0.4.0").unwrap();

        assert_eq!(read(folder.join("config.toml.previous")), None);
    }
}
