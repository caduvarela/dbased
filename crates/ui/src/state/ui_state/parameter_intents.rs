//! What a run does about the `:name` parameters of its statements (docs/PROJECT.md 29.3):
//! start with the values the tab knows, or ask for them.

use dbased_commands::{
    Command, ErrorInfo, ErrorKind, ExecuteTarget, ParameterValue, Parameters, RequestId, TabId,
};
use dbased_sql::{
    Dialect, MarkerPlace, RunScope, is_clearly_read_only, parameters_in, statements_in,
};

use super::{UiState, WriteQuestion};
use crate::state::{PendingExecute, RunValues};

/// One name the dialog asks about, in the order of its first marker.
#[derive(Debug, Clone)]
pub struct PromptRow {
    pub name: String,
    /// It takes several values: a marker alone in `IN (..)`.
    pub list: bool,
    /// It stands where a table or column is named, which no value can be.
    pub names_object: bool,
    pub secret: bool,
    /// What the tab has for it.
    pub value: Option<ParameterValue>,
}

/// Everything the values dialog shows, and the run waiting for it.
#[derive(Debug, Clone)]
pub struct ParameterPrompt {
    pub run: PendingExecute,
    pub rows: Vec<PromptRow>,
    /// The question of a connection that confirms writes, asked in the same dialog.
    pub confirm: Option<WriteQuestion>,
    /// The name whose field is wanted first.
    pub focus: Option<String>,
}

/// Whether a run may use what the tab knows without asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    WhatIsMissing,
    /// "Run with Other Values", with the field to start at.
    Always(Option<String>),
}

/// The next step of a run.
pub enum RunPlan {
    Start(PendingExecute),
    /// A write with no parameters on a connection that confirms writes.
    Confirm(PendingExecute, WriteQuestion),
    /// Nothing to do but send these; the dialog follows the Core's answer.
    Send(Vec<Command>),
}

impl UiState {
    pub fn plan_run(&mut self, run: PendingExecute, ask: Ask) -> RunPlan {
        if self.parameter_probe.is_some() {
            return RunPlan::Send(Vec::new());
        }
        let rows = self.prompt_rows(run.tab, &run.script, run.target);
        let confirm = self.write_question(run.tab, &run.script, run.target);
        let Some((rows, writes)) = rows else {
            return match confirm {
                Some(question) => RunPlan::Confirm(run, question),
                None => RunPlan::Start(run),
            };
        };
        let known = self.known_values(run.tab, &rows);
        if let Some(values) = known
            && ask == Ask::WhatIsMissing
            && !writes
            && confirm.is_none()
        {
            let values = RunValues::new(values);
            return RunPlan::Start(PendingExecute { values, ..run });
        }
        let focus = match ask {
            Ask::Always(focus) => focus.or_else(|| rows.first().map(|row| row.name.clone())),
            Ask::WhatIsMissing => None,
        };
        let prompt = ParameterPrompt {
            run,
            rows,
            confirm,
            focus,
        };
        RunPlan::Send(vec![self.probe_parameters(prompt)])
    }

    /// The names the run has markers for, and whether a statement with one may write. `None`
    /// when the text goes as written.
    fn prompt_rows(
        &self,
        tab: TabId,
        script: &str,
        target: ExecuteTarget,
    ) -> Option<(Vec<PromptRow>, bool)> {
        let model = self.tabs.get(tab).filter(|tab| !tab.activity.is_busy())?;
        if !model.parameters.asks {
            return None;
        }
        let dialect = self.tab_dialect(tab)?;
        let spans = statements_in(script, run_scope(target), dialect)?;
        let mut rows: Vec<PromptRow> = Vec::new();
        let mut writes = false;
        for span in spans {
            let statement = span.text(script);
            let added = add_rows(&mut rows, statement, dialect);
            writes |= added && !is_clearly_read_only(statement, dialect);
        }
        for row in &mut rows {
            row.secret = model.parameters.secret(&row.name);
            row.value = model
                .parameters
                .known(&row.name)
                .and_then(|known| known.value.clone());
        }
        (!rows.is_empty()).then_some((rows, writes))
    }

    fn known_values(
        &self,
        tab: TabId,
        rows: &[PromptRow],
    ) -> Option<Vec<dbased_commands::Parameter>> {
        let names: Vec<String> = rows.iter().map(|row| row.name.clone()).collect();
        self.tabs.get(tab)?.parameters.values_for(&names)
    }

    /// An `Execute` with no value at all, which the Core refuses before it claims or sends
    /// anything: it says whether values can be given here before any are asked for.
    fn probe_parameters(&mut self, prompt: ParameterPrompt) -> Command {
        let request = self.ids.request();
        let command = Command::Execute {
            request,
            tab: prompt.run.tab,
            script: prompt.run.script.clone(),
            target: prompt.run.target,
            confirmed: false,
            parameters: Parameters::Values(Vec::new()),
        };
        self.parameter_probe = Some((request, Box::new(prompt)));
        command
    }

    /// Whether `request` was a probe, which this answers.
    pub(super) fn parameter_probe_failed(&mut self, request: RequestId, error: &ErrorInfo) -> bool {
        let Some((_, prompt)) = self.parameter_probe.take_if(|(probe, _)| *probe == request) else {
            return false;
        };
        match error.kind {
            // @NOTE: an unconfirmed write is refused before its values are looked at; the
            // dialog asks about both.
            ErrorKind::ParametersMissing { .. } | ErrorKind::WriteNotConfirmed => {
                self.parameter_prompt = Some(*prompt);
            }
            _ => self.show_notice(crate::i18n::error_message(error)),
        }
        true
    }

    /// Runs with the values of the dialog, and remembers them.
    pub fn run_with_values(
        &mut self,
        prompt: ParameterPrompt,
        values: Vec<dbased_commands::Parameter>,
    ) -> Vec<Command> {
        if let Some(model) = self.tabs.get_mut(prompt.run.tab) {
            model.parameters.remember(&values);
        }
        self.run_asked(prompt, RunValues::new(values))
    }

    /// "Run as written": the text untouched.
    pub fn run_as_written(&mut self, prompt: ParameterPrompt) -> Vec<Command> {
        self.run_asked(prompt, RunValues::AS_WRITTEN)
    }

    fn run_asked(&mut self, prompt: ParameterPrompt, values: RunValues) -> Vec<Command> {
        let confirm = prompt.confirm;
        self.start_run(PendingExecute {
            values,
            confirmed: confirm.is_some(),
            allowed_commit: confirm.and_then(|question| question.also_saves),
            ..prompt.run
        })
    }

    pub fn asks_parameters(&self, tab: TabId) -> bool {
        self.tabs.get(tab).is_some_and(|tab| tab.parameters.asks)
    }

    pub fn toggle_asking_parameters(&mut self, tab: TabId) {
        if let Some(model) = self.tabs.get_mut(tab) {
            model.parameters.asks = !model.parameters.asks;
        }
    }
}

fn run_scope(target: ExecuteTarget) -> RunScope {
    match target {
        ExecuteTarget::All => RunScope::All,
        ExecuteTarget::Current { cursor } => RunScope::Current { cursor },
        ExecuteTarget::Selection { start, end } => RunScope::Selection { start, end },
    }
}

/// Whether `statement` has a marker, after adding the names that are new.
fn add_rows(rows: &mut Vec<PromptRow>, statement: &str, dialect: Dialect) -> bool {
    let markers = parameters_in(statement, dialect);
    for marker in &markers {
        let name = marker.name(statement);
        let at = rows.iter().position(|row| row.name == name);
        let at = at.unwrap_or_else(|| {
            rows.push(PromptRow {
                name: name.to_string(),
                list: false,
                names_object: false,
                secret: false,
                value: None,
            });
            rows.len() - 1
        });
        rows[at].list |= marker.place == MarkerPlace::List;
        rows[at].names_object |= marker.place == MarkerPlace::Name;
    }
    !markers.is_empty()
}
