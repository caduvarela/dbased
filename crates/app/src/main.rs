// @NOTE: without this Windows opens a console window behind the app; debug builds keep it so
// startup messages stay visible.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

#[cfg(not(feature = "fake-core"))]
use std::sync::Arc;
use std::time::Duration;

use dbased_commands::{COMMAND_CAPACITY, CoreLink, EVENT_CAPACITY, bridge};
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
    let empty = scenario.is_some_and(|(scenario, ..)| scenario.starts_empty());
    #[cfg(not(feature = "fake-core"))]
    let empty = false;
    let (core_task, notices) = start_core(&runtime, core_link, empty);

    #[cfg(feature = "fake-core")]
    match scenario {
        Some((scenario, dark, portuguese)) => {
            dbased_ui::run_scenario(ui_link, scenario, dark, portuguese);
        }
        None => dbased_ui::run(ui_link, notices),
    }
    #[cfg(not(feature = "fake-core"))]
    dbased_ui::run(ui_link, notices);

    // @NOTE: the UI link is gone, so the Core sees the closed channel and shuts down on its own.
    // @NOTE: the timer must be created inside the runtime, hence the async block.
    let shutdown =
        runtime.block_on(async { tokio::time::timeout(SHUTDOWN_BUDGET, core_task).await });
    if shutdown.is_err() {
        eprintln!("the Core did not shut down within {SHUTDOWN_BUDGET:?}; exiting anyway");
    }
    ExitCode::SUCCESS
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

#[cfg(feature = "fake-core")]
fn start_core(
    runtime: &Runtime,
    core_link: CoreLink,
    empty: bool,
) -> (JoinHandle<()>, Vec<StartupNotice>) {
    use dbased_commands::fake::FakeCore;

    let core = if empty {
        FakeCore::without_connections()
    } else {
        FakeCore::new()
    };
    (runtime.spawn(core.serve(core_link)), Vec::new())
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
fn start_core(
    runtime: &Runtime,
    core_link: CoreLink,
    _empty: bool,
) -> (JoinHandle<()>, Vec<StartupNotice>) {
    use dbased_core::{
        ConnectionStore, Core, CoreDependencies, DefaultConnector, InMemorySecretStore,
        KeychainSecretStore, SecretStore,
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

    let core = Core::new(CoreDependencies {
        connection_store,
        secret_store,
        connector: Arc::new(DefaultConnector),
    });
    (runtime.spawn(core.run(core_link)), notices)
}
