// @NOTE: without this Windows opens a console window behind the app; debug builds keep it so
// startup messages stay visible.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

#[cfg(not(feature = "fake-core"))]
use std::sync::Arc;
use std::time::Duration;

use dbased_commands::{COMMAND_CAPACITY, CoreLink, EVENT_CAPACITY, RestoredSession, bridge};
use dbased_ui::StartupNotice;
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;

/// The Core's drain timeout plus a margin (docs/PROJECT.md 11.3).
const SHUTDOWN_BUDGET: Duration = Duration::from_secs(12);

fn main() -> ExitCode {
    // @NOTE: GPUI owns the main thread, so database work runs on the runtime's own workers.
    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("failed to start tokio runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    let (ui_link, core_link) = bridge(COMMAND_CAPACITY, EVENT_CAPACITY);
    #[cfg(all(feature = "perf", target_os = "linux"))]
    if let Some(run) = perf_from_args() {
        start_perf_core(&runtime, core_link, run);
        dbased_ui::run_perf(ui_link, run);
        return ExitCode::SUCCESS;
    }
    #[cfg(feature = "fake-core")]
    let scenario = match scenario_from_args() {
        Ok(scenario) => scenario,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };
    #[cfg(feature = "fake-core")]
    let fixture = scenario.map_or(Fixture::default(), |(scenario, ..)| Fixture {
        empty: scenario.starts_empty(),
        production: scenario.uses_production(),
        folders: scenario.uses_folders(),
        environments: scenario.uses_environments(),
        saving_fails: scenario.saving_fails(),
        history: scenario.has_history(),
        damaged_history: scenario.history_was_damaged(),
        portions: scenario.loads_in_portions(),
        two_keys: scenario.has_two_keys(),
        parameter_history: scenario.has_parameter_history(),
    });
    #[cfg(not(feature = "fake-core"))]
    let fixture = Fixture::default();
    // @NOTE: read now: once an update replaced the binary, the system no longer says where it
    // was.
    #[cfg(not(feature = "fake-core"))]
    let executable = std::env::current_exe().ok();
    let Started {
        core_task,
        notices,
        restored,
    } = start_core(&runtime, core_link, fixture);

    #[cfg(feature = "fake-core")]
    match scenario {
        Some((scenario, dark, portuguese)) => {
            dbased_ui::run_scenario(ui_link, scenario, dark, portuguese);
        }
        None => {
            dbased_ui::run(ui_link, notices, restored);
        }
    }
    #[cfg(not(feature = "fake-core"))]
    let relaunch = dbased_ui::run(ui_link, notices, restored);

    // @NOTE: the UI link is gone, so the Core sees the closed channel and shuts down on its own.
    // @NOTE: the timer must be created inside the runtime, hence the async block.
    let shutdown =
        runtime.block_on(async { tokio::time::timeout(SHUTDOWN_BUDGET, core_task).await });
    if shutdown.is_err() {
        eprintln!("the Core did not shut down within {SHUTDOWN_BUDGET:?}; exiting anyway");
    }
    #[cfg(not(feature = "fake-core"))]
    if relaunch {
        // @NOTE: only now, so that the new one finds the session files free.
        drop(runtime);
        start_again(executable);
    }
    ExitCode::SUCCESS
}

/// Opens the version an update has just put in place.
#[cfg(not(feature = "fake-core"))]
fn start_again(executable: Option<std::path::PathBuf>) {
    let Some(executable) = executable else {
        eprintln!("DBased was updated; open it again");
        return;
    };
    if let Err(error) = std::process::Command::new(&executable).spawn() {
        eprintln!("DBased was updated but did not start again: {error}");
    }
}

/// `--perf <run>`: one benchmark of scripts/perf.sh (dev/README.md).
#[cfg(all(feature = "perf", target_os = "linux"))]
fn perf_from_args() -> Option<dbased_ui::PerfRun> {
    let mut args = std::env::args().skip(1);
    if args.next()? != "--perf" {
        return None;
    }
    dbased_ui::PerfRun::parse(&args.next()?)
}

#[cfg(all(feature = "perf", target_os = "linux"))]
fn start_perf_core(runtime: &Runtime, core_link: CoreLink, run: dbased_ui::PerfRun) {
    use dbased_commands::fake::FakeCore;

    let core = match run {
        dbased_ui::PerfRun::IdleEmpty => FakeCore::without_connections(),
        _ => FakeCore::with_generated_tables(10_000),
    };
    runtime.spawn(core.serve(core_link));
}

struct Started {
    core_task: JoinHandle<()>,
    notices: Vec<StartupNotice>,
    /// The last session, read before the window opens (docs/PROJECT.md 18.4).
    restored: RestoredSession,
}

/// What the saved connections of a screenshot scenario are like.
#[derive(Debug, Default, Clone, Copy)]
#[cfg_attr(not(feature = "fake-core"), allow(dead_code))]
struct Fixture {
    empty: bool,
    production: bool,
    folders: bool,
    environments: bool,
    saving_fails: bool,
    history: bool,
    damaged_history: bool,
    portions: bool,
    parameter_history: bool,
    two_keys: bool,
}

/// One more key on `orders.user_id`, so that its arrow offers a list.
#[cfg(feature = "fake-core")]
fn add_second_key(core: &mut dbased_commands::fake::FakeCore) {
    use dbased_commands::{KeyDetail, KeyKind, ReferentialAction, TableName};

    let public = |name: &str| TableName {
        schema: "public".to_string(),
        name: name.to_string(),
    };
    let key = KeyDetail {
        kind: KeyKind::Foreign {
            target: public("invoices"),
            target_columns: vec!["id".to_string()],
            on_update: ReferentialAction::NoAction,
            on_delete: ReferentialAction::NoAction,
        },
        name: None,
        columns: vec!["user_id".to_string()],
        states: Vec::new(),
    };
    core.add_key(public("orders"), key);
}

#[cfg(feature = "fake-core")]
fn start_core(runtime: &Runtime, core_link: CoreLink, fixture: Fixture) -> Started {
    use dbased_commands::fake::FakeCore;

    let mut core = if fixture.empty {
        FakeCore::without_connections()
    } else if fixture.saving_fails {
        FakeCore::with_failing_session()
    } else if fixture.parameter_history {
        FakeCore::with_parameter_history()
    } else if fixture.history {
        FakeCore::with_history()
    } else if fixture.folders {
        FakeCore::with_folders()
    } else {
        FakeCore::new()
    };
    if fixture.two_keys {
        add_second_key(&mut core);
    }
    if fixture.environments {
        core = core.with_environments();
    }
    if fixture.portions {
        core = core.portioned();
    }
    if fixture.production {
        core = core.marked_production();
    }
    if fixture.damaged_history {
        let broken = "~/.local/state/dbased/history/history.broken-20261226.db".into();
        core = core.with_history_notice(dbased_commands::HistoryNotice::Replaced { broken });
    }
    let restored = core.saved_session();
    Started {
        core_task: runtime.spawn(core.serve(core_link)),
        notices: Vec::new(),
        restored,
    }
}

/// `--scenario <name> [--theme dark|light] [--language en|pt-BR]`: a deterministic screenshot state (dev/README.md).
#[cfg(feature = "fake-core")]
fn scenario_from_args() -> Result<Option<(dbased_ui::Scenario, bool, bool)>, String> {
    let mut name = None;
    let mut dark = true;
    let mut portuguese = false;
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--scenario" => name = args.next(),
            "--theme" => match args.next().as_deref() {
                Some("dark") => dark = true,
                Some("light") => dark = false,
                _ => return Err("--theme takes dark or light".to_string()),
            },
            "--language" => match args.next().as_deref() {
                Some("en") => portuguese = false,
                Some("pt-BR") => portuguese = true,
                _ => return Err("--language takes en or pt-BR".to_string()),
            },
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let Some(name) = name else {
        return Ok(None);
    };
    let Some(scenario) = dbased_ui::Scenario::parse(&name) else {
        let known = dbased_ui::Scenario::NAMES.join(", ");
        return Err(format!("unknown scenario {name}; known: {known}"));
    };
    Ok(Some((scenario, dark, portuguese)))
}

#[cfg(not(feature = "fake-core"))]
fn start_core(runtime: &Runtime, core_link: CoreLink, _fixture: Fixture) -> Started {
    use dbased_commands::{SessionNotice, StorageProblem};
    use dbased_core::{
        ConnectionStore, Core, CoreDependencies, DefaultConnector, InMemorySecretStore,
        KeychainSecretStore, SecretStore, history, opened_files, session,
    };

    let _runtime_guard = runtime.enter();
    let mut notices = Vec::new();

    let secret_store: Arc<dyn SecretStore> = match KeychainSecretStore::new() {
        Ok(store) => Arc::new(store),
        Err(error) => {
            // @NOTE: without a keychain passwords live only for this session (docs/PROJECT.md 5.1).
            notices.push(StartupNotice::KeychainUnavailable {
                reason: error.to_string(),
            });
            Arc::new(InMemorySecretStore::default())
        }
    };

    let connection_store = match ConnectionStore::default_path() {
        Ok(path) => ConnectionStore::new(path),
        Err(error) => {
            // @NOTE: a temp-dir file keeps the app usable; the notice says where things go.
            notices.push(StartupNotice::NoConfigDirectory {
                reason: error.to_string(),
            });
            ConnectionStore::new(std::env::temp_dir().join("dbased").join("config.toml"))
        }
    };

    // @NOTE: before anything writes the file.
    if let Err(error) = connection_store.keep_copy_before(env!("CARGO_PKG_VERSION")) {
        eprintln!("no copy of the settings was made before this version: {error}");
    }
    if let Some(failed) = dbased_core::take_failed_update() {
        notices.push(StartupNotice::UpdateNotInstalled {
            version: failed.version,
            log: failed.log.display().to_string(),
        });
    }

    let restore = connection_store.restores_session();
    let limits = connection_store.limits();
    let (session_store, restored) = match session::default_directory() {
        Ok(directory) => {
            let (store, restored) = session::open(directory, restore);
            (Some(store), restored)
        }
        Err(error) => {
            eprintln!("the session cannot be saved: {error}");
            let restored = RestoredSession {
                saving: restore,
                notices: vec![SessionNotice::NotSaving {
                    problem: StorageProblem::NoDirectory,
                }],
                ..RestoredSession::default()
            };
            (None, restored)
        }
    };

    let history_directory = history::default_directory()
        .inspect_err(|error| eprintln!("the history cannot be saved: {error}"))
        .ok();

    let core = Core::new(CoreDependencies {
        connection_store,
        secret_store,
        connector: Arc::new(DefaultConnector),
        session_store,
        history_directory,
        opened_directory: opened_files::default_directory()
            .inspect_err(|error| eprintln!("values cannot be opened elsewhere: {error}"))
            .ok(),
        limits,
    });
    Started {
        core_task: runtime.spawn(core.run(core_link)),
        notices,
        restored,
    }
}
