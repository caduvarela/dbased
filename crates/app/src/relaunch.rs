//! The end of a run: the Core closes and, after an update that replaced the binary, DBased
//! starts again (docs/PROJECT.md 33.5).

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use tokio::runtime::Runtime;
use tokio::task::JoinHandle;

/// The Core's drain timeout plus a margin (docs/PROJECT.md 11.3).
const SHUTDOWN_BUDGET: Duration = Duration::from_secs(12);

/// How this run was started.
pub(crate) struct Start {
    executable: Option<PathBuf>,
    arguments: Vec<OsString>,
}

impl Start {
    // @NOTE: to be read at startup: once an update replaced the binary, the system no longer
    // says where it was.
    pub(crate) fn current() -> Self {
        Self {
            executable: std::env::current_exe().ok(),
            arguments: std::env::args_os().skip(1).collect(),
        }
    }

    /// Opens the version an update has just put in place, with the same environment.
    fn again(self) {
        let Some(executable) = self.executable else {
            eprintln!("DBased was updated; open it again");
            return;
        };
        if let Err(error) = Command::new(&executable).args(self.arguments).spawn() {
            eprintln!("DBased was updated but did not start again: {error}");
        }
    }
}

/// Waits for the Core to close, then starts what `again` says.
pub(crate) fn finish(runtime: Runtime, core_task: JoinHandle<()>, again: Option<Start>) {
    // @NOTE: the UI link is gone, so the Core sees the closed channel and shuts down on its own.
    // @NOTE: the timer must be created inside the runtime, hence the async block.
    let shutdown =
        runtime.block_on(async { tokio::time::timeout(SHUTDOWN_BUDGET, core_task).await });
    if shutdown.is_err() {
        eprintln!("the Core did not shut down within {SHUTDOWN_BUDGET:?}; exiting anyway");
    }
    // @NOTE: only now, so that the new one finds the session files free.
    drop(runtime);
    if let Some(start) = again {
        start.again();
    }
}

// @NOTE: only the `tar.gz`, a Linux package, starts itself again. The test binary plays the
// DBased that ends, and a script at its place plays the one that starts.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::fs::{self, File, TryLockError};
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::process::Stdio;
    use std::sync::Arc;
    use std::thread;
    use std::time::Instant;

    use dbased_commands::{COMMAND_CAPACITY, EVENT_CAPACITY, bridge};
    use dbased_core::{
        ConnectionStore, Core, CoreDependencies, DefaultConnector, InMemorySecretStore, session,
    };

    use super::*;

    const FOLDER_VARIABLE: &str = "DBASED_RELAUNCH_TEST";
    const LIMIT: Duration = Duration::from_secs(20);

    const NEW_DBASED: &str = r#"#!/bin/sh
exec >/dev/null 2>&1
folder=${0%/app/dbased}
echo start >>"$folder/starts"
{
    echo "$0"
    pwd
    echo "$DBASED_RELAUNCH_TEST"
    for argument in "$@"; do echo "<$argument>"; done
    [ -e "$folder/core-closed" ] && echo "the Core had closed"
    flock -n "$folder/session/1/lock" true && echo "the session was free"
    old=$(cat "$folder/old-pid")
    tries=0
    while kill -0 "$old" && [ "$tries" -lt 200 ]; do sleep 0.05; tries=$((tries + 1)); done
    kill -0 "$old" || echo "the old one ended"
} >"$folder/report.part"
mv "$folder/report.part" "$folder/report"
"#;

    #[test]
    fn the_new_version_starts_once_from_the_same_place_after_the_old_one_closed() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().canonicalize().unwrap();
        let executable = folder.join("app/dbased");
        let started_in = folder.join("started-in");
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::create_dir(&started_in).unwrap();
        fs::write(&executable, NEW_DBASED).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();

        let old = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "relaunch::tests::the_dbased_that_ends"])
            .env(FOLDER_VARIABLE, &folder)
            .current_dir(&started_in)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(old.success());

        let report = wait_for(&folder.join("report"));
        let expected = [
            executable.to_str().unwrap(),
            started_in.to_str().unwrap(),
            folder.to_str().unwrap(),
            "<--first>",
            "<two words>",
            "the Core had closed",
            "the session was free",
            "the old one ended",
        ];
        assert_eq!(report.lines().collect::<Vec<_>>(), expected);
        let starts = fs::read_to_string(folder.join("starts")).unwrap();
        assert_eq!(starts, "start\n");
    }

    fn wait_for(file: &Path) -> String {
        let limit = Instant::now() + LIMIT;
        loop {
            if let Ok(text) = fs::read_to_string(file) {
                return text;
            }
            assert!(Instant::now() < limit, "the new version said nothing");
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Run by the test above in a process of its own; on its own it does nothing.
    #[test]
    fn the_dbased_that_ends() {
        let Some(folder) = std::env::var_os(FOLDER_VARIABLE).map(PathBuf::from) else {
            return;
        };
        fs::write(folder.join("old-pid"), std::process::id().to_string()).unwrap();
        let runtime = Runtime::new().unwrap();
        let (ui_link, core_link) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
        let connection_store = ConnectionStore::new(folder.join("config.toml"));
        let (session_store, _) = session::open(folder.join("session"), true);
        let lock = File::open(folder.join("session/1/lock")).unwrap();
        assert!(matches!(lock.try_lock(), Err(TryLockError::WouldBlock)));
        drop(lock);
        let limits = connection_store.limits();
        let core = {
            let _runtime_guard = runtime.enter();
            Core::new(CoreDependencies {
                connection_store,
                secret_store: Arc::new(InMemorySecretStore::default()),
                connector: Arc::new(DefaultConnector),
                session_store: Some(session_store),
                history_directory: None,
                opened_directory: None,
                limits,
            })
        };
        let closed = folder.join("core-closed");
        let core_task = runtime.spawn(async move {
            // @NOTE: slow enough that a start which does not wait for the Core is seen.
            tokio::time::sleep(Duration::from_millis(300)).await;
            core.run(core_link).await;
            fs::write(closed, "").unwrap();
        });
        drop(ui_link);
        let again = Start {
            executable: Some(folder.join("app/dbased")),
            arguments: vec!["--first".into(), "two words".into()],
        };

        finish(runtime, core_task, Some(again));
    }
}
