//! What a result says about itself (docs/PROJECT.md 25.1, 26): the bar at the end of the tab
//! row, with loading more and the count, and the bands above the body.

use dbased_commands::ResultStatus;
use gpui::{
    Context, Div, Hsla, InteractiveElement as _, ParentElement as _, SharedString, Styled as _,
    div, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{ButtonVariants as _, DropdownButton},
    h_flex,
    menu::PopupMenuItem,
    spinner::Spinner,
};
use gpui_kit_assets::IconName;

use super::ResultPanel;
use crate::{
    client,
    registry::ActionId,
    state::{LoadAll, ResultModel, Total, counted_tooltip, format_count},
    toolbar,
};

/// Room for "5,000,000 rows", for "Load 10,000 more" and for the three buttons.
const STATUS_WIDTH: f32 = 112.0;
const LOAD_WIDTH: f32 = 244.0;
const ACTIONS_WIDTH: f32 = 68.0;

/// What a tab without a result shows in place of the bar.
// @NOTE: the dock scrolls to a new tab by the width the tabs had one frame earlier, so a bar
// that appears or grows with that tab would cover it.
pub(super) fn empty_bar() -> Div {
    bar()
        .child(load_slot())
        .child(status_slot())
        .child(actions_slot())
}

fn bar() -> Div {
    // @NOTE: tabs scroll and give way; nothing here may shrink or wrap.
    h_flex().flex_shrink_0().gap_2().whitespace_nowrap()
}

fn load_slot() -> Div {
    h_flex().min_w(px(LOAD_WIDTH)).justify_end().gap_1()
}

fn status_slot() -> Div {
    h_flex().min_w(px(STATUS_WIDTH)).justify_end().text_xs()
}

fn actions_slot() -> Div {
    h_flex().min_w(px(ACTIONS_WIDTH)).justify_end().gap_1()
}

impl ResultPanel {
    /// The dock draws this in the tab row, for the displayed result of an open dock only.
    pub(super) fn render_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let model = self.state.read(cx).result(self.result)?.clone();
        let exportable = model.exportable_origin().is_some();
        let load = self.render_load(&model, cx);
        let status = self.render_status(&model, cx);
        let mut bar = bar()
            .debug_selector(|| "result-bar".to_string())
            .child(load)
            .child(status);
        if let Some(line) = self.strip_texts(cx).line {
            let shown = SharedString::from(line.clone());
            bar = bar.child(
                div()
                    .debug_selector(move || format!("result-selection:{line}"))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(shown),
            );
        }
        let bar = bar.child(self.render_actions(exportable, cx));
        Some(bar)
    }

    /// "Load 1,000 more" with its sizes, or what stops the load that is running.
    fn render_load(&self, model: &ResultModel, cx: &mut Context<Self>) -> Div {
        if model.loading.is_some() {
            return load_slot()
                .child(Spinner::new().xsmall())
                .child(self.render_cancel_load(cx));
        }
        if !model.has_more_rows() {
            return load_slot();
        }
        let state = self.state.read(cx);
        let rows = state.portion_rows(model.tab);
        let enabled = state.can_load_more(self.result);
        let choices = state.portion_choices();
        let again = model.status() == Some(ResultStatus::MoreRows);
        let tooltip = if again {
            tr!("totals.run_again_tooltip", count = format_count(rows))
        } else {
            tr!("totals.read_on_tooltip")
        };
        let mut button = crate::focus::button("load-more", cx)
            .label(load_label(rows))
            .tooltip(tooltip)
            .disabled(!enabled)
            .on_click(cx.listener(|panel, _, _, cx| panel.load_more(None, cx)));
        if again {
            button = button.icon(IconName::RefreshCw);
        }
        let panel = cx.entity().downgrade();
        let split = DropdownButton::new("load-more-split")
            .button(button)
            .dropdown_menu(move |menu, _, _| {
                choices.iter().copied().fold(menu, |menu, choice| {
                    let panel = panel.clone();
                    let item = PopupMenuItem::new(load_label(choice))
                        .checked(choice == rows)
                        .disabled(!enabled)
                        .on_click(move |_, _, cx| {
                            panel
                                .update(cx, |panel, cx| panel.load_more(Some(choice), cx))
                                .ok();
                        });
                    menu.item(item)
                })
            })
            .menu_accessibility_label(tr!("totals.load_menu"))
            .disabled(!enabled)
            .outline()
            .xsmall();
        load_slot()
            .child(toolbar::tagged("load-more", split))
            .child(self.render_load_all(model, enabled, cx))
    }

    /// Named with the number of rows once they were counted.
    fn render_load_all(&self, model: &ResultModel, enabled: bool, cx: &mut Context<Self>) -> Div {
        let total = model.total.counted().map(|total| total.rows);
        let label = match total.filter(|total| *total > model.row_count()) {
            Some(total) => tr!("totals.load_all_counted", count = format_count(total)),
            None => tr!("totals.load_all"),
        };
        let button = crate::focus::button("load-all", cx)
            .label(label)
            .tooltip(tr!("totals.load_all_tooltip"))
            .disabled(!enabled)
            .outline()
            .xsmall()
            .on_click(cx.listener(|panel, _, _, cx| panel.load_all(cx)));
        toolbar::tagged("load-all", button)
    }

    pub(crate) fn load_all(&mut self, cx: &mut Context<Self>) {
        let result = self.result;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.load_all_result(result)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    fn confirm_load_all(&mut self, cx: &mut Context<Self>) {
        let result = self.result;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.confirm_load_all(result)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    fn dismiss_load_all(&mut self, cx: &mut Context<Self>) {
        let result = self.result;
        self.state.update(cx, |state, cx| {
            state.dismiss_load_all(result);
            cx.notify();
        });
    }

    /// The question before many rows are loaded.
    fn load_all_question(&self, model: &ResultModel, cx: &Context<Self>) -> Option<Div> {
        if model.load_all != Some(LoadAll::Asking) {
            return None;
        }
        let total = model.total.counted().map(|total| total.rows);
        let mut text = match total.filter(|total| *total > model.row_count()) {
            Some(total) => tr!("totals.ask_counted", count = format_count(total)),
            None => tr!(
                "totals.ask_unknown",
                count = format_count(model.row_count())
            ),
        };
        if model.status() == Some(ResultStatus::MoreRows) {
            text = format!("{text} {}", tr!("totals.ask_runs_again"));
        }
        let yes = crate::focus::button("load-all-yes", cx)
            .label(tr!("totals.ask_yes"))
            .primary()
            .xsmall()
            .on_click(cx.listener(|panel, _, _, cx| panel.confirm_load_all(cx)));
        let no = crate::focus::button("load-all-no", cx)
            .label(tr!("totals.ask_no"))
            .ghost()
            .xsmall()
            .on_click(cx.listener(|panel, _, _, cx| panel.dismiss_load_all(cx)));
        let question = h_flex()
            .px_3()
            .py_1()
            .gap_2()
            .flex_shrink_0()
            .text_xs()
            .border_b_1()
            .border_color(cx.theme().border)
            .debug_selector(|| "load-all-question".to_string())
            .child(SharedString::from(text))
            .child(toolbar::tagged("load-all-yes", yes))
            .child(toolbar::tagged("load-all-no", no));
        Some(question)
    }

    fn render_cancel_load(&self, cx: &mut Context<Self>) -> Div {
        let button = crate::focus::button("cancel-load", cx)
            .label(tr!("totals.cancel_load"))
            .tooltip(tr!("totals.cancel_load_tooltip"))
            .outline()
            .xsmall()
            .on_click(cx.listener(|panel, _, _, cx| panel.cancel_load(cx)));
        toolbar::tagged("cancel-load", button)
    }

    /// The rows, which count them all when there are more than the ones loaded.
    fn render_status(&self, model: &ResultModel, cx: &mut Context<Self>) -> Div {
        let color = status_color(model, cx);
        let status = SharedString::from(model.status_line());
        let slot = status_slot()
            .debug_selector({
                let status = status.clone();
                move || format!("result-status:{status}")
            })
            .text_color(color);
        if model.total.counting().is_some() {
            let cancel = crate::focus::button("cancel-count", cx)
                .label(tr!("totals.counting"))
                .tooltip(tr!("totals.cancel_count_tooltip"))
                .ghost()
                .xsmall()
                .on_click(cx.listener(|panel, _, _, cx| panel.cancel_count(cx)));
            return slot
                .gap_1()
                .child(status)
                .child(Spinner::new().xsmall())
                .child(toolbar::tagged("cancel-count", cancel));
        }
        if !model.can_be_counted() {
            return slot.child(status);
        }
        let tooltip = match &model.total {
            Total::Counted(count) => counted_tooltip(*count),
            _ => tr!("totals.count_tooltip"),
        };
        let count = crate::focus::button("count-rows", cx)
            .icon(IconName::Sigma)
            .label(status)
            .tooltip(tooltip)
            .ghost()
            .xsmall()
            .text_color(color)
            .on_click(cx.listener(|panel, _, _, cx| panel.count_rows(cx)));
        slot.child(toolbar::tagged("count-rows", count))
    }

    fn render_actions(&self, exportable: bool, cx: &mut Context<Self>) -> Div {
        let export = exportable.then(|| {
            toolbar::tagged(
                "export-csv",
                toolbar::icon_button("export-csv", IconName::Download, ActionId::ExportResult, cx)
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
                    cx,
                )
                .xsmall()
                .on_click(cx.listener(|panel, _, window, cx| panel.autosize_columns(window, cx))),
            )
        });
        let value = self.has_grid().then(|| {
            toolbar::tagged(
                "show-value",
                toolbar::icon_button("show-value", IconName::PanelRight, ActionId::ShowValue, cx)
                    .xsmall()
                    .on_click(cx.listener(|panel, _, _, cx| panel.toggle_value(cx))),
            )
        });
        actions_slot()
            .children(value)
            .children(autosize)
            .children(export)
    }

    pub fn load_more(&mut self, rows: Option<u64>, cx: &mut Context<Self>) {
        let result = self.result;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.load_more_result(result, rows)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    fn cancel_load(&mut self, cx: &mut Context<Self>) {
        let result = self.result;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            let tab = state.result(result).map(|model| model.tab);
            tab.map_or_else(Vec::new, |tab| state.cancel(tab))
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    pub fn count_rows(&mut self, cx: &mut Context<Self>) {
        let result = self.result;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.count_result(result)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    fn cancel_count(&mut self, cx: &mut Context<Self>) {
        let result = self.result;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.cancel_result_count(result)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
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
        let part = model.sorts_a_part().then(|| {
            band(tr!("sort.loaded_only"), cx.theme().muted_foreground, cx)
                .debug_selector(|| "sorted-part-notice".to_string())
        });
        let question = self.load_all_question(model, cx);
        let copy = self.strip_texts(cx).problem.map(|problem| {
            band(problem, cx.theme().warning, cx).debug_selector(|| "copy-notice".to_string())
        });
        let texts = notice.into_iter().chain(rollback).chain(part);
        texts.chain(question).chain(copy).collect()
    }
}

fn load_label(rows: u64) -> String {
    tr!("totals.load_more", count = format_count(rows))
}

fn status_color(model: &ResultModel, cx: &Context<ResultPanel>) -> Hsla {
    if model.load_failure.is_some() || matches!(model.total, Total::Failed(_)) {
        return cx.theme().danger;
    }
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
