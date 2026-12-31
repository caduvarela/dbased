//! Updates in the dispatcher (docs/PROJECT.md 33.5). Nothing runs without a command, and one
//! download runs at a time.

use std::sync::Arc;

use dbased_commands::{ErrorInfo, ErrorKind, Event, RequestId, UpdateProblem};
use tokio_util::sync::CancellationToken;

use super::{Completion, Dispatcher, TaskRole};
use crate::update::Updater;

pub(super) struct Updates {
    updater: Arc<Updater>,
    /// The download that a newer one or `CancelUpdate` stops.
    downloading: Option<(RequestId, CancellationToken)>,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            updater: Arc::new(Updater::official()),
            downloading: None,
        }
    }
}

impl Dispatcher {
    pub(super) fn check_for_update(&mut self, request: RequestId) {
        self.run_update(
            request,
            |updater| updater.check(),
            move |available| Event::UpdateChecked { request, available },
        );
    }

    pub(super) fn download_update(&mut self, request: RequestId) {
        let token = self.stopping.child_token();
        let previous = self.updates.downloading.replace((request, token.clone()));
        if let Some((_, previous)) = previous {
            previous.cancel();
        }
        let limit = self.limits.update_bytes();
        let events = self.events.clone();
        self.run_update(
            request,
            move |updater| {
                updater.download(limit, &token, &mut |bytes, total| {
                    let progress = Event::UpdateProgress {
                        request,
                        bytes,
                        total,
                    };
                    events.try_send(progress).ok();
                })
            },
            move |update| Event::UpdateDownloaded { request, update },
        );
    }

    /// A no-op for anything but the running download.
    pub(super) fn cancel_update(&mut self, request: RequestId) {
        if let Some((running, token)) = &self.updates.downloading
            && *running == request
        {
            token.cancel();
        }
    }

    pub(super) fn install_update(&mut self, request: RequestId) {
        self.run_update(
            request,
            |updater| updater.install(),
            move |()| Event::RequestCompleted { request },
        );
    }

    fn run_update<T: Send + 'static>(
        &mut self,
        request: RequestId,
        work: impl FnOnce(&Updater) -> Result<T, UpdateProblem> + Send + 'static,
        done: impl FnOnce(T) -> Event + Send + 'static,
    ) {
        let updater = Arc::clone(&self.updates.updater);
        let events = self.events.clone();
        let stopping = self.stopping.clone();
        self.spawn_task(TaskRole::Request(request), async move {
            let working = tokio::task::spawn_blocking(move || work(&updater));
            let joined = tokio::select! {
                joined = working => joined,
                // @NOTE: a server that does not answer must not hold back the closing of
                // the connections; the thread ends on its own.
                () = stopping.cancelled() => return Completion::Done,
            };
            let terminal = match joined {
                Ok(Ok(value)) => done(value),
                Ok(Err(problem)) => failed(request, problem),
                Err(error) => Event::RequestFailed {
                    request,
                    error: info(
                        ErrorKind::Internal,
                        format!("the update task failed: {error}"),
                    ),
                },
            };
            events.send(terminal).await.ok();
            Completion::Done
        });
    }
}

fn failed(request: RequestId, problem: UpdateProblem) -> Event {
    let error = info(ErrorKind::Update(problem), message(problem).to_owned());
    Event::RequestFailed { request, error }
}

fn info(kind: ErrorKind, message: String) -> ErrorInfo {
    ErrorInfo {
        kind,
        message,
        database: None,
        identity: None,
    }
}

fn message(problem: UpdateProblem) -> &'static str {
    match problem {
        UpdateProblem::Unreachable => "GitHub could not be reached",
        UpdateProblem::RateLimited { .. } => "GitHub asked to wait before asking again",
        UpdateProblem::BadAnswer => "the answer could not be understood",
        UpdateProblem::NotVerified => "this download could not be verified and was not installed",
        UpdateProblem::TooLarge => "the new version is larger than the limit",
        UpdateProblem::NoFile => "the release has no file for this installation",
        UpdateProblem::NoKey => "this build holds no key to verify a download with",
        UpdateProblem::Storage => "the update could not be written or started",
        UpdateProblem::Cancelled => "the download was cancelled",
        UpdateProblem::NothingToInstall => "there is no verified download to install",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::time::Duration;

    use async_channel::Receiver;
    use dbased_commands::{Command, InstallKind, Limits, bridge};

    use super::*;
    use crate::service::{
        ConnectionStore, CoreDependencies, DefaultConnector, InMemorySecretStore,
    };
    use crate::update::test_server::{Answer, Publication, TestInstall, TestKey, TestServer};

    async fn next(events: &Receiver<Event>) -> Event {
        loop {
            let event = tokio::time::timeout(Duration::from_secs(20), events.recv())
                .await
                .expect("no event")
                .unwrap();
            if !matches!(event, Event::ConnectionsChanged { .. }) {
                return event;
            }
        }
    }

    fn problem_of(event: Event) -> (RequestId, ErrorKind) {
        match event {
            Event::RequestFailed { request, error } => (request, error.kind),
            other => panic!("not a failure: {other:?}"),
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn commands_check_download_cancel_and_install() {
        let server = TestServer::start();
        let install = TestInstall::new(InstallKind::WindowsInstaller);
        let key = TestKey::new();
        let name = "dbased-0.5.0-windows-x64-setup.exe";
        let release = Publication::new(&key, "0.5.0", name, &[3; 200_000]);
        release.publish(&server);
        let slow = Answer::ok(release.file.clone()).paused(Duration::from_millis(500));
        server.serve(&release.path(name), slow);

        let (ui, core) = bridge(64, 256);
        let dependencies = CoreDependencies {
            connection_store: ConnectionStore::new(install.directory.path().join("config.toml")),
            secret_store: Arc::new(InMemorySecretStore::default()),
            connector: Arc::new(DefaultConnector),
            session_store: None,
            history_directory: None,
            opened_directory: None,
            limits: Limits::default(),
        };
        let mut dispatcher = Dispatcher::new(dependencies, core.events);
        dispatcher.updates.updater = Arc::new(install.updater(&server, &[&key]));
        let running = tokio::spawn(dispatcher.run(core.commands));
        let send = async |command| ui.commands.send(command).await.unwrap();
        assert!(server.asked().is_empty());

        let request = RequestId(1);
        send(Command::InstallUpdate { request }).await;
        let nothing = ErrorKind::Update(UpdateProblem::NothingToInstall);
        assert_eq!(problem_of(next(&ui.events).await), (request, nothing));

        let request = RequestId(2);
        send(Command::CheckForUpdate { request }).await;
        let Event::UpdateChecked { available, .. } = next(&ui.events).await else {
            panic!("not checked");
        };
        assert_eq!(available.unwrap().bytes, Some(200_000));

        let request = RequestId(3);
        send(Command::DownloadUpdate { request }).await;
        let first = next(&ui.events).await;
        assert!(matches!(
            first,
            Event::UpdateProgress { total: 200_000, .. }
        ));
        send(Command::CancelUpdate { request }).await;
        let cancelled = loop {
            match next(&ui.events).await {
                Event::UpdateProgress { .. } => {}
                other => break other,
            }
        };
        let kind = ErrorKind::Update(UpdateProblem::Cancelled);
        assert_eq!(problem_of(cancelled), (request, kind));
        assert!(install.downloaded().is_empty());

        let request = RequestId(4);
        send(Command::DownloadUpdate { request }).await;
        let downloaded = loop {
            match next(&ui.events).await {
                Event::UpdateProgress { .. } => {}
                other => break other,
            }
        };
        assert!(matches!(downloaded, Event::UpdateDownloaded { .. }));

        let request = RequestId(5);
        send(Command::InstallUpdate { request }).await;
        assert!(matches!(
            next(&ui.events).await,
            Event::RequestCompleted { .. }
        ));
        assert_eq!(install.started.lock().unwrap().len(), 1);

        drop(ui);
        running.await.unwrap();
    }
}
