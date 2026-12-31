//! Gathering what runs in the background from the other models (docs/PROJECT.md 33.4).

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use dbased_commands::{Command, ConnectionId, ConnectionState, LimitKey, ResultId, TabId};

use super::UiState;
use crate::state::{
    CopyStatus, ExportPhase,
    background::{Observed, Place, Rules, Task, TaskKey, TaskKind, TaskPhase},
    tabs::{Activity, LastRun},
    total::Total,
    updates::{DownloadEnd, Stage},
};

impl UiState {
    pub fn background_rules(&self) -> Rules {
        let limit = self.limits.get(LimitKey::FinishedTasks);
        Rules {
            delay: Duration::from_secs(self.limits.get(LimitKey::BackgroundSeconds)),
            limit: usize::try_from(limit).unwrap_or(usize::MAX),
        }
    }

    /// Looks at what runs; `shown` are the editor tabs on screen.
    pub fn observe_background(&mut self, now: Instant, shown: &HashSet<TabId>) {
        let mut observed = Vec::new();
        self.observe_runs(shown, &mut observed);
        self.observe_counts(&mut observed);
        self.observe_exports(&mut observed);
        self.observe_copy(&mut observed);
        self.observe_connections(&mut observed);
        self.observe_download(&mut observed);
        let rules = self.background_rules();
        // @NOTE: taken out so that how a task ended can be read from the other models.
        let mut background = std::mem::take(&mut self.background);
        let dropped =
            background.observe(observed, now, rules, |task| self.how_it_ended(task, shown));
        self.background = background;
        for request in dropped {
            self.exports.dismiss(request);
        }
    }

    /// Runs and "Load all": a page loaded by itself is neither.
    fn observe_runs(&self, shown: &HashSet<TabId>, observed: &mut Vec<Observed>) {
        for tab in self.tabs.iter() {
            let Some(request) = tab.activity.request() else {
                continue;
            };
            let load = self
                .results
                .values()
                .find(|result| result.loading == Some(request));
            let (key, kind, quiet) = match load {
                Some(result) if result.loading_all => {
                    (TaskKey::LoadAll(request), TaskKind::LoadAll, false)
                }
                Some(_) => continue,
                None => {
                    let on_screen = shown.contains(&tab.id);
                    (TaskKey::Run(request), TaskKind::Query, on_screen)
                }
            };
            observed.push(Observed {
                key,
                kind,
                place: Place::Tab(tab.id),
                at: self.tab_place(tab.connection, tab.id),
                cancelling: matches!(tab.activity, Activity::Cancelling(_)),
                quiet,
                over: false,
            });
        }
    }

    fn observe_counts(&self, observed: &mut Vec<Observed>) {
        let count = |request, place, at| Observed {
            key: TaskKey::Count(request),
            kind: TaskKind::Count,
            place,
            at,
            cancelling: false,
            quiet: false,
            over: false,
        };
        for result in self.results.values() {
            let tab = self.tabs.get(result.tab);
            if let (Some(request), Some(tab)) = (result.total.counting(), tab) {
                let at = self.tab_place(tab.connection, tab.id);
                observed.push(count(request, Place::Tab(tab.id), at));
            }
        }
        for browse in self.browses.iter() {
            if let Some(request) = browse.total.counting() {
                let at = self.object_place(browse.connection, &browse.table.name);
                observed.push(count(request, Place::Browse(browse.id), at));
            }
        }
    }

    fn observe_exports(&self, observed: &mut Vec<Observed>) {
        for job in self.exports.jobs() {
            let (place, at) = match job.source {
                Some((connection, Some(tab))) if self.tabs.get(tab).is_some() => {
                    (Place::Tab(tab), self.tab_place(connection, tab))
                }
                Some((connection, _)) => (Place::Nowhere, self.connections.name(connection)),
                None => (Place::Nowhere, String::new()),
            };
            observed.push(Observed {
                key: TaskKey::Export(job.request),
                kind: TaskKind::Export,
                place,
                at,
                cancelling: job.phase == ExportPhase::Cancelling,
                quiet: false,
                over: !job.is_active(),
            });
        }
    }

    fn observe_copy(&self, observed: &mut Vec<Observed>) {
        let Some((request, result, status)) = self.copy.latest() else {
            return;
        };
        if !matches!(status, CopyStatus::Waiting | CopyStatus::Copying) {
            return;
        }
        let (place, at) = self.result_place(result);
        observed.push(Observed {
            key: TaskKey::Copy(request),
            kind: TaskKind::Copy,
            place,
            at,
            cancelling: false,
            quiet: *status == CopyStatus::Waiting,
            over: false,
        });
    }

    fn observe_connections(&self, observed: &mut Vec<Observed>) {
        let waiting = |key, kind, connection| Observed {
            key,
            kind,
            place: Place::Nowhere,
            at: self.connections.name(connection),
            cancelling: false,
            quiet: false,
            over: false,
        };
        for connection in self.connections.items() {
            let id = connection.id;
            if connection.state == ConnectionState::Connecting {
                observed.push(waiting(TaskKey::Connect(id), TaskKind::Connect, id));
            }
            if self.names.is_loading(id) {
                observed.push(waiting(TaskKey::Names(id), TaskKind::Names, id));
            }
        }
    }

    fn observe_download(&self, observed: &mut Vec<Observed>) {
        let Stage::Downloading {
            request,
            cancelling,
            ..
        } = self.updates.stage
        else {
            return;
        };
        let available = self.updates.available.as_ref();
        observed.push(Observed {
            key: TaskKey::Update(request),
            kind: TaskKind::Update,
            place: Place::Nowhere,
            at: available.map_or_else(String::new, |found| found.version.clone()),
            cancelling,
            quiet: false,
            over: false,
        });
    }

    fn tab_place(&self, connection: ConnectionId, tab: TabId) -> String {
        let name = self.connections.name(connection);
        match self.tabs.get(tab) {
            Some(tab) => format!("{name} · {}", tab.title),
            None => name,
        }
    }

    fn object_place(&self, connection: ConnectionId, object: &str) -> String {
        format!("{} · {object}", self.connections.name(connection))
    }

    /// Where the rows of `result` are shown, a query's or a table's.
    fn result_place(&self, result: ResultId) -> (Place, String) {
        let tab = self
            .results
            .get(&result)
            .and_then(|model| self.tabs.get(model.tab));
        if let Some(tab) = tab {
            return (Place::Tab(tab.id), self.tab_place(tab.connection, tab.id));
        }
        let browse = self
            .browses
            .iter()
            .find(|browse| browse.result() == Some(result));
        match browse {
            Some(browse) => (
                Place::Browse(browse.id),
                self.object_place(browse.connection, &browse.table.name),
            ),
            None => (Place::Nowhere, String::new()),
        }
    }

    fn how_it_ended(&self, task: &Task, shown: &HashSet<TabId>) -> Option<TaskPhase> {
        let cancelling = task.phase == TaskPhase::Cancelling;
        let gone = || Some(TaskPhase::Cancelled);
        match task.key {
            TaskKey::Run(_) => {
                let Place::Tab(tab) = task.place else {
                    return gone();
                };
                // @NOTE: a run that ends in front of the user needs no line.
                if shown.contains(&tab) {
                    return None;
                }
                self.how_run_ended(tab, cancelling)
            }
            TaskKey::LoadAll(_) => {
                let Place::Tab(tab) = task.place else {
                    return gone();
                };
                let results = self.results.values().filter(|result| result.tab == tab);
                let failure = results
                    .filter(|result| result.loading_all)
                    .find_map(|result| result.load_failure.as_deref());
                match failure {
                    _ if cancelling || self.tabs.get(tab).is_none() => gone(),
                    Some(failure) => Some(TaskPhase::failed(failure)),
                    None => Some(TaskPhase::Completed),
                }
            }
            TaskKey::Count(_) => match self.total_of(task.place) {
                Some(Total::Counted(_)) => Some(TaskPhase::Completed),
                Some(Total::Failed(message)) => Some(TaskPhase::failed(message)),
                _ => gone(),
            },
            TaskKey::Export(request) => {
                let job = self
                    .exports
                    .jobs()
                    .iter()
                    .find(|job| job.request == request)?;
                match &job.phase {
                    ExportPhase::Completed => Some(TaskPhase::Completed),
                    ExportPhase::Failed(reason) => Some(TaskPhase::failed(reason)),
                    _ => gone(),
                }
            }
            TaskKey::Copy(request) => match self.copy.latest() {
                Some((latest, _, status)) if latest == request => match status {
                    CopyStatus::Failed(message) => Some(TaskPhase::failed(message)),
                    CopyStatus::TooLarge { .. } => {
                        Some(TaskPhase::failed(crate::i18n::text("background.too_large")))
                    }
                    _ => Some(TaskPhase::Completed),
                },
                _ => gone(),
            },
            TaskKey::Connect(connection) => {
                match (self.connections.state_of(Some(connection)), &task.failure) {
                    (Some(ConnectionState::Connected), _) => Some(TaskPhase::Completed),
                    (_, Some(failure)) => Some(TaskPhase::failed(failure)),
                    _ => gone(),
                }
            }
            TaskKey::Names(connection) => match self.names.error(connection) {
                Some(error) => Some(TaskPhase::failed(&crate::i18n::error_message(error))),
                None if self.names.index(connection).is_some() => Some(TaskPhase::Completed),
                None => gone(),
            },
            TaskKey::Update(request) => match &self.updates.ended {
                Some((ended, end)) if *ended == request => Some(match end {
                    DownloadEnd::Completed => TaskPhase::Completed,
                    DownloadEnd::Cancelled => TaskPhase::Cancelled,
                    DownloadEnd::Failed(message) => TaskPhase::failed(message),
                }),
                _ => gone(),
            },
        }
    }

    fn how_run_ended(&self, tab: TabId, cancelling: bool) -> Option<TaskPhase> {
        let Some(model) = self.tabs.get(tab) else {
            return Some(TaskPhase::Cancelled);
        };
        match &model.last_run {
            Some(LastRun::Completed | LastRun::NothingToRun) => Some(TaskPhase::Completed),
            Some(LastRun::Cancelled { .. }) => Some(TaskPhase::Cancelled),
            Some(LastRun::Failed { message }) => Some(TaskPhase::failed(message)),
            Some(LastRun::StoppedOnError { .. }) => {
                let results = model.results.iter().filter_map(|id| self.results.get(id));
                let error = results
                    .filter_map(|result| result.outcome.as_ref()?.error.as_ref())
                    .next_back();
                let message = match error {
                    Some(error) => error.message.clone(),
                    None => model.last_run.as_ref()?.label(),
                };
                Some(TaskPhase::failed(&message))
            }
            None => cancelling.then_some(TaskPhase::Cancelled),
        }
    }

    fn total_of(&self, place: Place) -> Option<&Total> {
        match place {
            Place::Browse(browse) => self.browses.get(browse).map(|model| &model.total),
            Place::Tab(tab) => {
                let results = self.results.values().filter(|result| result.tab == tab);
                let mut totals = results.map(|result| &result.total);
                totals.find(|total| !matches!(total, Total::NotCounted))
            }
            Place::Nowhere => None,
        }
    }

    /// The cancel of the list, which is the one of its kind.
    pub fn cancel_task(&mut self, id: u64) -> Vec<Command> {
        let Some(task) = self.background.get(id) else {
            return Vec::new();
        };
        let (key, place) = (task.key, task.place);
        match (key, place) {
            (TaskKey::Run(request) | TaskKey::LoadAll(request), Place::Tab(tab)) => {
                let current = self.tabs.get(tab).and_then(|tab| tab.activity.request());
                if current != Some(request) {
                    return Vec::new();
                }
                self.cancel(tab)
            }
            (TaskKey::Count(request), Place::Browse(browse)) => {
                let counting = self.browses.get(browse).map(|model| model.total.counting());
                if counting != Some(Some(request)) {
                    return Vec::new();
                }
                self.drop_table_count(browse)
            }
            (TaskKey::Count(request), _) => {
                let result = self
                    .results
                    .values()
                    .find(|result| result.total.counting() == Some(request))
                    .map(|result| result.id);
                result.map_or_else(Vec::new, |result| self.cancel_result_count(result))
            }
            (TaskKey::Export(request), _) => self.cancel_export(request),
            (TaskKey::Copy(_), _) => self.drop_copy().into_iter().collect(),
            (TaskKey::Update(_), _) => self.cancel_download(),
            _ => Vec::new(),
        }
    }

    /// Stops waiting for the answer to a cancel of a run, at the price of the tab's session.
    pub fn give_up_task(&mut self, id: u64) -> Vec<Command> {
        match self.background.get(id).map(|task| task.place) {
            Some(Place::Tab(tab)) => self.give_up_cancel(tab),
            _ => Vec::new(),
        }
    }

    pub fn open_background(&mut self) {
        self.background.open();
    }

    pub fn close_background(&mut self) {
        let limit = self.background_rules().limit;
        for request in self.background.close(limit) {
            self.exports.dismiss(request);
        }
    }

    pub fn remove_task(&mut self, id: u64) {
        for request in self.background.remove(id) {
            self.exports.dismiss(request);
        }
    }

    pub fn clear_tasks(&mut self) {
        for request in self.background.clear() {
            self.exports.dismiss(request);
        }
    }
}
