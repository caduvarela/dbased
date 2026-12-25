//! The exports in progress or just ended, above the status bar. They live here, not in a
//! result tab, because an export outlives the result it came from.

use dbased_commands::RequestId;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, div,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit_assets::IconName;

use super::Workspace;
use crate::state::{ExportJob, ExportPhase};

impl Workspace {
    pub(super) fn render_export_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let jobs = self.state.read(cx).exports.jobs().to_vec();
        if jobs.is_empty() {
            return None;
        }
        let mut strip = v_flex()
            .flex_shrink_0()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().status_bar);
        for job in jobs {
            strip = strip.child(self.render_export(&job, cx));
        }
        Some(strip.into_any_element())
    }

    fn render_export(&self, job: &ExportJob, cx: &mut Context<Self>) -> AnyElement {
        let color = match job.phase {
            ExportPhase::Completed => cx.theme().success,
            ExportPhase::Failed(_) => cx.theme().danger,
            ExportPhase::Cancelled => cx.theme().warning,
            ExportPhase::Running | ExportPhase::Cancelling => cx.theme().foreground,
        };
        let request = job.request;
        let button = if job.is_active() {
            let cancel = Button::new(("cancel-export", request.0))
                .icon(IconName::Square)
                .tooltip("Cancel the export")
                .xsmall()
                .ghost()
                .disabled(job.phase == ExportPhase::Cancelling)
                .on_click(cx.listener(move |workspace, _, _, cx| {
                    workspace.cancel_export(request, cx);
                }));
            div()
                .debug_selector(|| "cancel-export".to_string())
                .child(cancel)
        } else {
            let dismiss = Button::new(("dismiss-export", request.0))
                .icon(IconName::Close)
                .tooltip("Dismiss")
                .xsmall()
                .ghost()
                .on_click(cx.listener(move |workspace, _, _, cx| {
                    workspace.dismiss_export(request, cx);
                }));
            div()
                .debug_selector(|| "dismiss-export".to_string())
                .child(dismiss)
        };
        h_flex()
            .px_3()
            .py_0p5()
            .gap_3()
            .items_center()
            .justify_between()
            .text_xs()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(color)
                    .child(SharedString::from(job.message())),
            )
            .child(button.flex_shrink_0())
            .into_any_element()
    }

    fn cancel_export(&mut self, request: RequestId, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.cancel_export(request)
        });
        self.dispatch(commands, cx);
    }

    fn dismiss_export(&mut self, request: RequestId, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.exports.dismiss(request);
            cx.notify();
        });
    }
}
