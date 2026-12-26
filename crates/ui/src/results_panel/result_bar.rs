//! What a result says about itself (docs/PROJECT.md 25.1): the bar at the end of the tab row,
//! and the bands above the body.

use dbased_commands::ResultStatus;
use gpui::{
    Context, Div, Hsla, InteractiveElement as _, ParentElement as _, SharedString, Styled as _, div,
};
use gpui_component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit_assets::IconName;

use super::ResultPanel;
use crate::{registry::ActionId, state::ResultModel, toolbar};

impl ResultPanel {
    /// The dock draws this in the tab row, for the displayed result of an open dock only.
    pub(super) fn render_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let model = self.state.read(cx).result(self.result)?;
        let color = status_color(model, cx);
        let exportable = model.exportable_origin().is_some();
        let status = SharedString::from(model.status_line());
        // @NOTE: tabs scroll and give way; nothing here may shrink or wrap.
        let bar = h_flex()
            .debug_selector(|| "result-bar".to_string())
            .flex_shrink_0()
            .gap_2()
            .whitespace_nowrap()
            .child(
                div()
                    .debug_selector({
                        let status = status.clone();
                        move || format!("result-status:{status}")
                    })
                    .text_xs()
                    .text_color(color)
                    .child(status),
            )
            .child(self.render_actions(exportable, cx));
        Some(bar)
    }

    fn render_actions(&self, exportable: bool, cx: &mut Context<Self>) -> Div {
        let export = exportable.then(|| {
            toolbar::tagged(
                "export-csv",
                toolbar::icon_button("export-csv", IconName::Download, ActionId::ExportCsv)
                    .xsmall()
                    .on_click(cx.listener(|panel, _, window, cx| panel.open_export(window, cx))),
            )
        });
        let autosize = self.has_grid().then(|| {
            toolbar::tagged(
                "autosize-columns",
                toolbar::icon_button(
                    "autosize-columns",
                    IconName::MoveHorizontal,
                    ActionId::AutosizeColumns,
                )
                .xsmall()
                .on_click(cx.listener(|panel, _, window, cx| panel.autosize_columns(window, cx))),
            )
        });
        h_flex().gap_1().children(autosize).children(export)
    }

    /// The long texts, each present only while there is something to say.
    pub(super) fn render_notices(&self, model: &ResultModel, cx: &Context<Self>) -> Vec<Div> {
        // @NOTE: without a grid the body says it, so a band would say it twice.
        let notice = model.notice().filter(|_| self.has_grid()).map(|notice| {
            band(notice, status_color(model, cx), cx).debug_selector(|| "result-notice".to_string())
        });
        let rollback = self
            .state
            .read(cx)
            .rollback_notice(self.result)
            .map(|notice| {
                band(notice, cx.theme().warning, cx)
                    .debug_selector(|| "rolled-back-notice".to_string())
            });
        notice.into_iter().chain(rollback).collect()
    }
}

fn status_color(model: &ResultModel, cx: &Context<ResultPanel>) -> Hsla {
    match model.status() {
        Some(ResultStatus::Failed) => cx.theme().danger,
        Some(ResultStatus::Cancelled | ResultStatus::Truncated) => cx.theme().warning,
        _ => cx.theme().muted_foreground,
    }
}

fn band(text: String, color: Hsla, cx: &Context<ResultPanel>) -> Div {
    div()
        .px_3()
        .py_1()
        .flex_shrink_0()
        .text_xs()
        .text_color(color)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(SharedString::from(text))
}
