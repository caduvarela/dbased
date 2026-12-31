//! Running with `:name` parameters (docs/PROJECT.md Part 29): the run's next step, and the
//! values dialog.

use gpui::{Context, InteractiveElement, Window};

use super::Workspace;
use crate::{
    actions::{RunWithOtherValues, ToggleAskingParameters},
    confirm_write,
    editor_panel::RunMode,
    parameters_dialog,
    state::{Ask, PendingExecute, RunPlan, RunValues},
};

impl Workspace {
    pub(super) fn register_parameter_actions<E: InteractiveElement>(
        element: E,
        cx: &mut Context<Self>,
    ) -> E {
        element
            .on_action(
                cx.listener(|workspace, _: &RunWithOtherValues, window, cx| {
                    workspace.run_asking(RunMode::Current, Ask::Always(None), window, cx);
                }),
            )
            .on_action(cx.listener(|workspace, _: &ToggleAskingParameters, _, cx| {
                if workspace.state.read(cx).browses.active().is_some() {
                    return;
                }
                workspace.state.update(cx, |state, cx| {
                    if let Some(tab) = state.tabs.active_id() {
                        state.toggle_asking_parameters(tab);
                        cx.notify();
                    }
                });
            }))
    }

    /// Runs from the editor on screen, asking first for values it lacks, and where the
    /// connection confirms writes.
    pub fn run_asking(
        &mut self,
        mode: RunMode,
        ask: Ask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.read(cx).browses.active().is_some() {
            return;
        }
        let Some(editor) = self.active_editor(cx) else {
            return;
        };
        let run = {
            let editor = editor.read(cx);
            let (script, target) = editor.run_request(mode, cx);
            PendingExecute {
                tab: editor.tab(),
                script,
                target,
                confirmed: false,
                allowed_commit: None,
                values: RunValues::AS_WRITTEN,
                keep_results: mode == RunMode::NewResult,
            }
        };
        let plan = self.state.update(cx, |state, _| state.plan_run(run, ask));
        match plan {
            RunPlan::Start(run) => self.start_run(run, cx),
            RunPlan::Send(commands) => self.dispatch(commands, cx),
            RunPlan::Confirm(run, question) => {
                let also_saves = question.also_saves;
                // @NOTE: asked before `start_run`, which already drops the old results.
                let workspace = cx.entity();
                confirm_write::open(
                    self.state.clone(),
                    question,
                    move |_, cx| {
                        let confirmed = PendingExecute {
                            confirmed: true,
                            allowed_commit: also_saves,
                            ..run.clone()
                        };
                        workspace.update(cx, |workspace, cx| workspace.start_run(confirmed, cx));
                    },
                    window,
                    cx,
                );
            }
        }
    }

    pub(super) fn sync_parameter_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.read(cx).parameter_prompt.is_none() {
            return;
        }
        let prompt = self
            .state
            .update(cx, |state, _| state.parameter_prompt.take());
        if let Some(prompt) = prompt {
            let dialog =
                parameters_dialog::open(self.state.clone(), self.sink.clone(), prompt, window, cx);
            self.parameters_dialog = dialog.downgrade();
        }
    }

    #[cfg(any(test, feature = "scenarios"))]
    pub fn parameters_dialog(&self) -> Option<gpui::Entity<parameters_dialog::ParametersDialog>> {
        self.parameters_dialog.upgrade()
    }
}
