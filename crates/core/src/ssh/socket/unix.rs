//! A Unix socket in a new directory that only the user can enter. A lock held while the tunnel
//! lives tells a later start which directories a crash left behind.

use std::collections::HashMap;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use ring::rand::{SecureRandom as _, SystemRandom};
use tokio::net::{UnixListener, UnixStream};

use super::Endpoint;
use crate::files::owner_only;
use crate::ssh::error::SshError;

const PREFIX: &str = "dbased-ssh-";
const SOCKET_PREFIX: &str = ".s.PGSQL.";
const LOCK: &str = "lock";
/// The system's limit for a socket's path is about 104 bytes.
const LONGEST_BASE: usize = 60;
/// A directory without its lock yet may be one that is being made right now.
const UNLOCKED_GRACE: Duration = Duration::from_secs(60);

pub(crate) type LocalStream = UnixStream;

#[derive(Debug)]
pub(crate) struct LocalListener {
    listener: UnixListener,
    user: u32,
}

/// The directory of a tunnel. Dropping it removes it.
#[derive(Debug)]
pub(crate) struct SocketDirectory {
    path: PathBuf,
    _lock: Option<File>,
}

impl LocalListener {
    pub(crate) async fn bind(
        target_port: u16,
        variables: &HashMap<String, String>,
    ) -> Result<(Self, SocketDirectory, Endpoint), SshError> {
        remove_stale_sockets(variables).await;
        let user = own_user().map_err(socket_error)?;
        let base = base_directory(variables);
        let mut directory = SocketDirectory::create(&base).map_err(socket_error)?;
        directory.lock().map_err(socket_error)?;
        let socket = directory.path.join(format!("{SOCKET_PREFIX}{target_port}"));
        let listener = UnixListener::bind(&socket).map_err(socket_error)?;
        fs::set_permissions(&socket, Permissions::from_mode(0o600)).map_err(socket_error)?;
        let endpoint = Endpoint::Unix {
            directory: directory.path.clone(),
            socket,
        };
        Ok((Self { listener, user }, directory, endpoint))
    }

    /// The next client of the same user. Any other is closed.
    pub(crate) async fn accept(&self) -> io::Result<LocalStream> {
        loop {
            let (stream, _) = self.listener.accept().await?;
            if stream.peer_cred().is_ok_and(|peer| peer.uid() == self.user) {
                return Ok(stream);
            }
        }
    }
}

impl SocketDirectory {
    fn create(base: &Path) -> io::Result<Self> {
        let mut random = [0u8; 8];
        SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| io::Error::other("no random numbers"))?;
        let name = format!("{PREFIX}{:016x}", u64::from_le_bytes(random));
        let path = base.join(name);
        // @NOTE: not recursive, so one that already exists is an error and never reused.
        DirBuilder::new().mode(0o700).create(&path)?;
        let directory = Self { path, _lock: None };
        fs::set_permissions(&directory.path, Permissions::from_mode(0o700))?;
        Ok(directory)
    }

    fn lock(&mut self) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        let file = owner_only(&mut options).open(self.path.join(LOCK))?;
        file.try_lock().map_err(io::Error::from)?;
        self._lock = Some(file);
        Ok(())
    }
}

impl Drop for SocketDirectory {
    fn drop(&mut self) {
        remove_directory(&self.path);
    }
}

/// Removes what tunnels of a DBased that did not close left behind. Call it at start; each new
/// tunnel does it too.
pub async fn remove_stale_sockets(variables: &HashMap<String, String>) {
    let Ok(user) = own_user() else {
        return;
    };
    let mut bases = vec![base_directory(variables), std::env::temp_dir()];
    bases.push(PathBuf::from("/tmp"));
    bases.sort();
    bases.dedup();
    for base in bases {
        remove_stale_in(&base, user);
    }
}

fn remove_stale_in(base: &Path, user: u32) {
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(PREFIX) {
            continue;
        }
        let path = entry.path();
        // @NOTE: does not follow a link, and `/tmp` is shared with other users.
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_dir() && metadata.uid() == user && is_abandoned(&path, &metadata) {
            remove_directory(&path);
        }
    }
}

fn is_abandoned(directory: &Path, metadata: &fs::Metadata) -> bool {
    match File::open(directory.join(LOCK)) {
        // @NOTE: the lock is free only when its process is gone.
        Ok(lock) => lock.try_lock().is_ok(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => metadata
            .modified()
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > UNLOCKED_GRACE),
        Err(_) => false,
    }
}

/// Removes only the files a tunnel makes, never a whole tree.
fn remove_directory(path: &Path) {
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == LOCK || name.starts_with(SOCKET_PREFIX) {
            fs::remove_file(entry.path()).ok();
        }
    }
    fs::remove_dir(path).ok();
}

fn base_directory(variables: &HashMap<String, String>) -> PathBuf {
    let runtime = variables
        .get("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && path.is_dir());
    let base = runtime.unwrap_or_else(std::env::temp_dir);
    if base.as_os_str().len() > LONGEST_BASE {
        return PathBuf::from("/tmp");
    }
    base
}

/// The user this process runs as, asked without any `unsafe` call.
fn own_user() -> io::Result<u32> {
    let (one, _other) = UnixStream::pair()?;
    Ok(one.peer_cred()?.uid())
}

fn socket_error(error: io::Error) -> SshError {
    SshError::Socket(error.to_string())
}

#[cfg(test)]
mod tests;
