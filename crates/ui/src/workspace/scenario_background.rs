//! The background tasks of the screenshot scenarios.

use std::path::PathBuf;

use dbased_commands::{Event, ExportFormat, ExportNote, ExportStatus};
use gpui::{Context, Window};

use super::{Workspace, scenario::Step};
use crate::state::{ResultOrigin, RunValues};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundShot {
    /// The word in the status bar while a run goes on off screen.
    Running,
    /// The word of an export that ended and was not looked at.
    ExportFinished,
    List,
}

#[derive(Debug, Clone, Copy)]
pub enum BackgroundStep {
    /// Starts an export of `sql` without its dialog.
    Export(&'static str, &'static str),
    /// Ends the running export with something to say about the file.
    FinishWithNote,
    /// Cancels the run of the first tab without telling the Core, so it stays waiting.
    CancelUnanswered,
    /// Lets the running work grow old enough to be listed.
    Wait,
    Open,
}

impl BackgroundShot {
    pub const ALL: [(&'static str, Self); 3] = [
        ("background-running", Self::Running),
        ("background-export-finished", Self::ExportFinished),
        ("background-list", Self::List),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|(known, _)| *known == name)
            .map(|(_, shot)| shot)
    }

    pub(super) fn steps(self) -> Vec<Step> {
        use BackgroundStep::*;
        use Step::{Background, Connect, Key, RunAll, Sql};
        let left_running = vec![
            Connect,
            Sql("sleep"),
            RunAll,
            Key("ctrl-t"),
            Sql("select 1"),
        ];
        let waits = (0..8).map(|_| Background(Wait));
        let mut steps = left_running;
        match self {
            Self::Running => steps.extend(waits),
            Self::ExportFinished => steps.push(Background(Export("select 3", "orders.csv"))),
            Self::List => {
                steps.extend([
                    Background(Export("sleep", "customers.xlsx")),
                    Background(FinishWithNote),
                    Background(Export("select 3", "orders.csv")),
                    Background(Export("fail now", "invoices.csv")),
                    Background(Export("sleep", "events.csv")),
                    Background(CancelUnanswered),
                ]);
                steps.extend(waits);
                steps.push(Background(Open));
            }
        }
        steps
    }
}

impl Workspace {
    pub(super) fn apply_background_step(
        &mut self,
        step: BackgroundStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match step {
            BackgroundStep::Export(sql, file) => self.export_for_shot(sql, file, cx),
            BackgroundStep::FinishWithNote => {
                let jobs = self.state.read(cx).exports.jobs();
                let Some(request) = jobs
                    .iter()
                    .find(|job| job.is_active())
                    .map(|job| job.request)
                else {
                    return;
                };
                let finished = Event::ExportFinished {
                    request,
                    status: ExportStatus::Completed,
                    rows_written: 12_480,
                    bytes_written: 1_843_200,
                    notes: vec![ExportNote::ValuesCut(2)],
                };
                self.apply_events(vec![finished], window, cx);
            }
            BackgroundStep::CancelUnanswered => self.state.update(cx, |state, cx| {
                if let Some(tab) = state.tabs.iter_ids().first().copied() {
                    state.cancel(tab);
                    cx.notify();
                }
            }),
            BackgroundStep::Wait => {}
            BackgroundStep::Open => self.toggle_background(window, cx),
        }
    }

    fn export_for_shot(&mut self, sql: &str, file: &str, cx: &mut Context<Self>) {
        let Some((connection, tab)) = self
            .state
            .read(cx)
            .tabs
            .active()
            .map(|tab| (tab.connection, tab.id))
        else {
            return;
        };
        let origin = ResultOrigin {
            connection,
            tab: Some(tab),
            sql: sql.to_string(),
            values: RunValues::AS_WRITTEN,
        };
        let path = PathBuf::from("/home/ana/exports").join(file);
        let command = self.state.update(cx, |state, cx| {
            cx.notify();
            let format = ExportFormat::Json;
            state.start_export(origin, path, format, true).1
        });
        self.dispatch(vec![command], cx);
    }
}
