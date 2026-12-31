//! What runs in the background (docs/PROJECT.md 33.4): the tasks the UI already knows of,
//! and the ones that ended and are still listed. Time comes from the caller.

use std::time::{Duration, Instant};

use dbased_commands::{BrowseId, ConnectionId, RequestId, TabId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    /// A run in a tab.
    Query,
    LoadAll,
    Count,
    Export,
    /// A copy that takes long.
    Copy,
    /// Connecting, the tunnel included.
    Connect,
    /// Reading the names the search box reads.
    Names,
    /// Downloading a new version of DBased.
    Update,
}

impl TaskKind {
    pub fn label(self) -> &'static str {
        let key = match self {
            TaskKind::Query => "background.query",
            TaskKind::LoadAll => "background.load_all",
            TaskKind::Count => "background.count",
            TaskKind::Export => "background.export",
            TaskKind::Copy => "background.copy",
            TaskKind::Connect => "background.connect",
            TaskKind::Names => "background.names",
            TaskKind::Update => "background.update",
        };
        crate::i18n::text(key)
    }
}

/// What tells one piece of work from another while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskKey {
    Run(RequestId),
    LoadAll(RequestId),
    Count(RequestId),
    Export(RequestId),
    Copy(RequestId),
    Connect(ConnectionId),
    Names(ConnectionId),
    Update(RequestId),
}

/// The tab a click on a task goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Tab(TabId),
    Browse(BrowseId),
    Nowhere,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskPhase {
    Running,
    Cancelling,
    Completed,
    Cancelled,
    /// The first line of what went wrong.
    Failed(String),
}

impl TaskPhase {
    pub fn is_over(&self) -> bool {
        !matches!(self, TaskPhase::Running | TaskPhase::Cancelling)
    }

    pub fn failed(message: &str) -> Self {
        let line = message.lines().next().unwrap_or_default();
        TaskPhase::Failed(line.to_string())
    }
}

/// A piece of work as the UI's models show it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    pub key: TaskKey,
    pub kind: TaskKind,
    pub place: Place,
    /// Where it runs, as the list says it.
    pub at: String,
    pub cancelling: bool,
    /// Not worth listing now: the run of a tab on screen, or a copy still quick.
    pub quiet: bool,
    /// It is still held by its model after it ended, as an export is.
    pub over: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    /// Never used twice, so a click on a line cannot reach another task.
    pub id: u64,
    pub key: TaskKey,
    pub kind: TaskKind,
    pub place: Place,
    pub at: String,
    pub phase: TaskPhase,
    pub seen: bool,
    /// Why the connection it waits for was refused.
    pub failure: Option<String>,
    started: Instant,
    ended: Option<Instant>,
    cancelling_since: Option<Instant>,
    quiet: bool,
}

impl Task {
    pub fn is_over(&self) -> bool {
        self.phase.is_over()
    }

    pub fn can_be_cancelled(&self) -> bool {
        let stoppable = !matches!(self.kind, TaskKind::Connect | TaskKind::Names);
        stoppable && self.phase == TaskPhase::Running
    }

    /// How long it ran, or has been running.
    pub fn elapsed(&self, now: Instant) -> Duration {
        self.ended.unwrap_or(now).duration_since(self.started)
    }

    pub fn cancelling_for(&self, now: Instant) -> Option<Duration> {
        self.cancelling_since.map(|since| now.duration_since(since))
    }

    /// Whether it belongs in the list at `now`.
    fn listed(&self, now: Instant, delay: Duration) -> bool {
        self.is_over() || (!self.quiet && self.elapsed(now) >= delay)
    }
}

/// The settings that rule the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    /// How long work runs before it is listed.
    pub delay: Duration,
    /// The finished tasks kept.
    pub limit: usize,
}

/// What the status bar says, the most important first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Summary {
    Failed(usize),
    ExportFinished,
    Running(usize),
    Finished(usize),
}

impl Summary {
    pub fn text(self) -> String {
        match self {
            Summary::Failed(count) => tr_count!("background.failed", count as u64),
            Summary::ExportFinished => tr!("background.export_finished"),
            Summary::Running(count) => tr_count!("background.running", count as u64),
            Summary::Finished(count) => tr_count!("background.finished", count as u64),
        }
    }
}

#[derive(Debug, Default)]
pub struct BackgroundModel {
    /// In the order they started.
    tasks: Vec<Task>,
    last_id: u64,
    open: bool,
}

impl BackgroundModel {
    pub fn get(&self, id: u64) -> Option<&Task> {
        self.tasks.iter().find(|task| task.id == id)
    }

    /// The running ones, oldest first, then the finished ones, newest first.
    pub fn listed(&self, now: Instant, delay: Duration) -> Vec<&Task> {
        let running = self
            .tasks
            .iter()
            .filter(|task| !task.is_over() && task.listed(now, delay));
        let mut finished: Vec<&Task> = self.tasks.iter().filter(|task| task.is_over()).collect();
        finished.sort_by_key(|task| std::cmp::Reverse((task.ended, task.id)));
        running.chain(finished).collect()
    }

    /// `None` when there is nothing to say.
    pub fn summary(&self, now: Instant, delay: Duration) -> Option<Summary> {
        let unseen: Vec<&Task> = self
            .tasks
            .iter()
            .filter(|task| task.is_over() && !task.seen)
            .collect();
        let failed = unseen
            .iter()
            .filter(|task| matches!(task.phase, TaskPhase::Failed(_)))
            .count();
        if failed > 0 {
            return Some(Summary::Failed(failed));
        }
        let completed = || {
            unseen
                .iter()
                .filter(|task| task.phase == TaskPhase::Completed)
        };
        if completed().any(|task| task.kind == TaskKind::Export) {
            return Some(Summary::ExportFinished);
        }
        let running = self
            .tasks
            .iter()
            .filter(|task| !task.is_over() && task.listed(now, delay))
            .count();
        if running > 0 {
            return Some(Summary::Running(running));
        }
        let finished = completed().count();
        (finished > 0).then_some(Summary::Finished(finished))
    }

    /// When the next running task becomes old enough to be listed.
    pub fn next_due(&self, now: Instant, delay: Duration) -> Option<Instant> {
        self.tasks
            .iter()
            .filter(|task| !task.is_over() && !task.quiet)
            .map(|task| task.started + delay)
            .filter(|due| *due > now)
            .min()
    }

    /// Takes what runs now. `ended` says how a task that is no longer there ended, or `None`
    /// when there is nothing to keep of it. Returns the exports dropped from the list.
    pub fn observe(
        &mut self,
        observed: Vec<Observed>,
        now: Instant,
        rules: Rules,
        mut ended: impl FnMut(&Task) -> Option<TaskPhase>,
    ) -> Vec<RequestId> {
        let mut running = Vec::new();
        let mut over = Vec::new();
        for one in observed {
            let known = self.tasks.iter().position(|task| task.key == one.key);
            let live = known.filter(|index| !self.tasks[*index].is_over());
            // @NOTE: an export is held after it ended, and must not be listed twice.
            if one.over && live.is_none() && known.is_some() {
                continue;
            }
            let id = match live {
                Some(index) => self.update(index, &one, now),
                None => self.add(&one, now),
            };
            if one.over {
                over.push(id);
            } else {
                running.push(id);
            }
        }
        let gone: Vec<u64> = self
            .tasks
            .iter()
            .filter(|task| !task.is_over() && !running.contains(&task.id))
            .map(|task| task.id)
            .collect();
        for id in gone {
            self.end(id, now, rules.delay, &mut ended);
        }
        self.trim(rules.limit)
    }

    fn update(&mut self, index: usize, one: &Observed, now: Instant) -> u64 {
        let task = &mut self.tasks[index];
        task.place = one.place;
        task.at.clone_from(&one.at);
        task.quiet = one.quiet;
        if one.cancelling {
            task.phase = TaskPhase::Cancelling;
            task.cancelling_since.get_or_insert(now);
        }
        task.id
    }

    fn add(&mut self, one: &Observed, now: Instant) -> u64 {
        self.last_id += 1;
        self.tasks.push(Task {
            id: self.last_id,
            key: one.key,
            kind: one.kind,
            place: one.place,
            at: one.at.clone(),
            phase: TaskPhase::Running,
            seen: false,
            failure: None,
            started: now,
            ended: None,
            cancelling_since: None,
            quiet: one.quiet,
        });
        if one.cancelling {
            self.update(self.tasks.len() - 1, one, now);
        }
        self.last_id
    }

    /// Keeps the task as finished if it was listed; an export always is, since what it says
    /// is nowhere else.
    fn end(
        &mut self,
        id: u64,
        now: Instant,
        delay: Duration,
        ended: &mut impl FnMut(&Task) -> Option<TaskPhase>,
    ) {
        let Some(index) = self.tasks.iter().position(|task| task.id == id) else {
            return;
        };
        let open = self.open;
        let task = &mut self.tasks[index];
        let worth = task.kind == TaskKind::Export || task.listed(now, delay);
        match ended(task).filter(|_| worth) {
            Some(phase) => {
                task.phase = phase;
                task.ended = Some(now);
                task.seen = open;
            }
            None => {
                self.tasks.remove(index);
            }
        }
    }

    /// Why `connection` could not be reached, which can arrive after its state said so.
    pub fn connect_failed(&mut self, connection: ConnectionId, message: &str) {
        let key = TaskKey::Connect(connection);
        let Some(task) = self.tasks.iter_mut().rev().find(|task| task.key == key) else {
            return;
        };
        task.failure = Some(message.to_string());
        if task.phase == TaskPhase::Cancelled {
            task.phase = TaskPhase::failed(message);
            task.seen = self.open;
        }
    }

    /// Opening the list is seeing what ended.
    pub fn open(&mut self) {
        self.open = true;
        for task in &mut self.tasks {
            task.seen |= task.is_over();
        }
    }

    pub fn close(&mut self, limit: usize) -> Vec<RequestId> {
        self.open = false;
        self.trim(limit)
    }

    /// Forgets one finished task.
    pub fn remove(&mut self, id: u64) -> Vec<RequestId> {
        self.forget(|task| task.id == id && task.is_over())
    }

    /// Forgets every finished task.
    pub fn clear(&mut self) -> Vec<RequestId> {
        self.forget(Task::is_over)
    }

    fn forget(&mut self, mut unwanted: impl FnMut(&Task) -> bool) -> Vec<RequestId> {
        let mut exports = Vec::new();
        self.tasks.retain(|task| {
            let goes = unwanted(task);
            if goes && let TaskKey::Export(request) = task.key {
                exports.push(request);
            }
            !goes
        });
        exports
    }

    /// Keeps the newest `limit` finished tasks. Nothing goes while the list is being read,
    /// nor does a failure or an export before it was seen.
    fn trim(&mut self, limit: usize) -> Vec<RequestId> {
        if self.open {
            return Vec::new();
        }
        let finished = self.tasks.iter().filter(|task| task.is_over());
        let mut excess = finished.clone().count().saturating_sub(limit);
        let mut droppable: Vec<&Task> = finished
            .filter(|task| {
                let news =
                    task.kind == TaskKind::Export || matches!(task.phase, TaskPhase::Failed(_));
                task.seen || !news
            })
            .collect();
        droppable.sort_by_key(|task| (!task.seen, task.ended, task.id));
        excess = excess.min(droppable.len());
        let dropped: Vec<u64> = droppable[..excess].iter().map(|task| task.id).collect();
        self.forget(|task| dropped.contains(&task.id))
    }
}

/// `0:42`, `12:05`, `1:02:07`.
pub fn duration_text(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        return format!("{hours}:{minutes:02}:{seconds:02}");
    }
    format!("{minutes}:{seconds:02}")
}

#[cfg(test)]
mod tests;
