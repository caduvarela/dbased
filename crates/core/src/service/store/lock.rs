//! Two running instances take turns writing the config file.

use dbased_commands::CoreSentence;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, Instant};

use super::storage_error;
use crate::CoreError;

const WAIT: Duration = Duration::from_secs(2);
const PAUSE: Duration = Duration::from_millis(20);

/// Held until dropped.
pub(super) struct ConfigLock {
    _file: File,
}

impl ConfigLock {
    pub(super) fn acquire(path: &Path) -> Result<Self, CoreError> {
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|error| storage_error(CoreSentence::ConfigLockOpen, &error))?;
        let deadline = Instant::now() + WAIT;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(PAUSE);
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(CoreError::Storage(
                        CoreSentence::ConfigHeld.english().to_owned(),
                    ));
                }
                // @NOTE: a file system without locks must not make the config unwritable.
                Err(TryLockError::Error(error)) if error.kind() == ErrorKind::Unsupported => break,
                Err(TryLockError::Error(error)) => {
                    return Err(storage_error(CoreSentence::ConfigLock, &error));
                }
            }
        }
        Ok(Self { _file: file })
    }
}
