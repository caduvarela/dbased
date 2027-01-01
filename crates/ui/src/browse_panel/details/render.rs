//! How a structure view draws: the lists, the sentences that stand for them, and the parts it
//! puts in the toolbar of its tab.

use dbased_commands::Details;
use gpui::{
    AnyElement, App, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, SharedString, Styled as _, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, FocusableExt as _, Sizable as _, Size,
    button::ButtonVariants as _,
    input::Copy,
    scroll::{Scrollbar, ScrollbarMode},
    table::{DataTable, TableState},
    v_flex,
};
use gpui_kit_assets::IconName;

use super::{DetailsPane, ListDelegate, ListView, Shown, copy_selected_cell};
use crate::{
    browse_panel::details_text,
    look,
    registry::{self, ActionId},
    smooth_scroll::Scrolled,
    toolbar,
    toolbar_actions::ToolbarAction,
};

/// How much of the height the first of two lists may take.
const FIRST_LIST_SHARE: f32 = 0.6;
/// The title of a list and the border under its table.
const TITLE_HEIGHT: f32 = 40.0;

impl DetailsPane {
    /// What the toolbar of a view offers: Reload or Connect, and on DDL Copy and Open in
    /// New Query.
    pub fn actions(&self, pane: &Entity<Self>, cx: &App) -> Vec<ToolbarAction> {
        let mut actions = vec![self.reload_action(pane, cx)];
        if self.shown_ddl(cx).is_none() {
            return actions;
        }
        let copying = pane.clone();
        let copy = ToolbarAction::new(
            "ddl-copy",
            IconName::Copy,
            registry::tooltip(ActionId::CopyDdl),
            move |_, cx| copying.update(cx, |pane, cx| pane.copy_ddl(cx)),
        );
        let opening = pane.clone();
        let open = ToolbarAction::new(
            "ddl-open",
            IconName::Plus,
            registry::tooltip(ActionId::OpenDdlInQuery),
            move |_, cx| opening.update(cx, |pane, cx| pane.open_ddl_in_query(cx)),
        );
        actions.push(copy.labelled(crate::i18n::text("common.copy")));
        actions.push(open.labelled(crate::i18n::text("detail.open_in_query")));
        actions
    }

    fn reload_action(&self, pane: &Entity<Self>, cx: &App) -> ToolbarAction {
        let connected = self.state.read(cx).details_connected(self.id);
        let pane = pane.clone();
        if !connected {
            return ToolbarAction::new(
                "detail-connect",
                IconName::Plug,
                crate::i18n::text("common.connect"),
                move |_, cx| pane.update(cx, |pane, cx| pane.connect(cx)),
            )
            .labelled(crate::i18n::text("common.connect"));
        }
        ToolbarAction::new(
            "detail-reload",
            IconName::RefreshCw,
            crate::i18n::text("detail.reload_tooltip"),
            move |_, cx| pane.update(cx, |pane, cx| pane.reload(cx)),
        )
    }

    /// The line under the toolbar: the summary on Columns, and how current the view is.
    pub fn render_strip(&self, cx: &App) -> AnyElement {
        let mut strip = toolbar::strip(cx).px_3().gap_3();
        let state = self.state.read(cx);
        let Some((_, views)) = state.details(self.id) else {
            return strip.into_any_element();
        };
        let Some(section) = views.current() else {
            return strip.into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        if section.content.is_some() && section.request.is_some() {
            strip = strip.child(
                div()
                    .debug_selector(|| "detail-refreshing".to_string())
                    .text_color(muted)
                    .child(crate::i18n::text("explorer.refreshing")),
            );
        }
        if let (Some(_), Some(failure)) = (&section.content, &section.failure) {
            let text = tr!("detail.outdated", message = failure);
            strip = strip.child(
                div()
                    .debug_selector(|| "detail-outdated".to_string())
                    .truncate()
                    .text_color(cx.theme().warning)
                    .child(SharedString::from(text)),
            );
        }
        let content = section.content.as_deref();
        let refreshing = content.is_some() && section.request.is_some();
        let outdated = content.is_some() && section.failure.is_some();
        if !refreshing && !outdated && !matches!(content, Some(Details::Columns { .. })) {
            return div().into_any_element();
        }
        if let Some(Details::Columns { summary, .. }) = content {
            strip = strip.child(
                div()
                    .debug_selector(|| "detail-summary".to_string())
                    .truncate()
                    .text_color(muted)
                    .child(SharedString::from(details_text::summary_line(summary))),
            );
        }
        strip.into_any_element()
    }

    fn render_lines(&self, selector: &'static str, lines: Vec<String>, cx: &App) -> gpui::Div {
        v_flex()
            .debug_selector(move || selector.to_string())
            .p_3()
            .gap_1()
            .text_sm()
            .text_color(cx.theme().foreground)
            .children(lines.into_iter().map(SharedString::from))
    }

    /// What stands for a view that has no content yet.
    pub(super) fn render_waiting(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let failure = state
            .details(self.id)
            .and_then(|(_, views)| views.current()?.failure.clone());
        if let Some(failure) = failure {
            return self
                .render_lines("detail-failure", vec![failure], cx)
                .into_any_element();
        }
        if state.details_connected(self.id) {
            let loading = vec![crate::i18n::text("explorer.loading").to_string()];
            return self
                .render_lines("detail-loading", loading, cx)
                .into_any_element();
        }
        let message = vec![crate::i18n::text("detail.not_connected").to_string()];
        let connect = crate::focus::button("detail-connect-body", cx)
            .label(crate::i18n::text("common.connect"))
            .small()
            .primary()
            .on_click(cx.listener(|pane, _, _, cx| pane.connect(cx)));
        self.render_lines("detail-not-connected", message, cx)
            .items_start()
            .child(toolbar::tagged("detail-connect-offer", connect))
            .into_any_element()
    }

    fn render_list(&self, index: usize, list: &ListView, many: bool, cx: &App) -> gpui::Div {
        let table = list.table.read(cx);
        let rows = gpui_component::table::TableDelegate::rows_count(table.delegate(), cx);
        let title = list.title.map(|title| {
            div()
                .px_3()
                .pt_2()
                .pb_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(crate::i18n::text(title))
        });
        let body = if rows == 0 {
            div()
                .debug_selector(move || format!("detail-empty-{index}"))
                .px_3()
                .py_1()
                .text_sm()
                .child(crate::i18n::text(list.empty))
                .into_any_element()
        } else {
            let sizes = look::sizes(cx);
            let row_height = sizes.grid_row(cx.theme().font_size);
            let data = DataTable::new(&list.table)
                .with_size(Size::Size(row_height))
                .header_row_height(sizes.grid_header.max(row_height))
                .bordered(false)
                .focus_ring(false)
                .scroll_bounce(false)
                .scrollbar_visible(false, false);
            let header = sizes.grid_header.max(row_height);
            let bars = scrollbars(&list.table, header, cx);
            // @NOTE: on the list itself, so a menu that sends Copy reaches it whatever
            // has the keyboard by then.
            let copied = list.table.clone();
            div()
                .debug_selector(move || format!("detail-list-{index}"))
                .on_action(move |_: &Copy, _, cx| copy_selected_cell(&copied, cx))
                .relative()
                .flex_1()
                .min_h_0()
                // @NOTE: the bars stay in sight, in room of their own past the last row
                // and column.
                .pr(Scrollbar::width())
                .pb(Scrollbar::width())
                .text_sm()
                .child(list.smooth_scroll.wrap(
                    Scrolled::table(&list.table, cx),
                    list.table.entity_id(),
                    data,
                ))
                .children(bars)
                .into_any_element()
        };
        let section = v_flex().min_h_0().children(title).child(body);
        // @NOTE: the first of two lists takes only its rows, up to its share.
        if many && index == 0 {
            let sizes = look::sizes(cx);
            let row_height = sizes.grid_row(cx.theme().font_size);
            let header = sizes.grid_header.max(row_height);
            let height = header + row_height * rows as f32 + px(TITLE_HEIGHT) + Scrollbar::width();
            let section = section
                .flex_shrink_0()
                .max_h(gpui::relative(FIRST_LIST_SHARE));
            return section.when(rows > 0, |section| section.h(height));
        }
        section.flex_1()
    }

    pub(super) fn render_shown(&self, shown: &Shown, cx: &App) -> AnyElement {
        match shown {
            Shown::Ddl(view) => view.render(cx).into_any_element(),
            Shown::Message(lines) => self
                .render_lines("detail-message", lines.clone(), cx)
                .into_any_element(),
            Shown::Lists { lists, footer } => {
                let many = lists.len() > 1;
                let footer_lines = footer.iter().map(|line| {
                    div()
                        .debug_selector(|| "detail-limit".to_string())
                        .flex_shrink_0()
                        .px_3()
                        .py_1()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(*line)
                });
                v_flex()
                    .size_full()
                    .children(
                        lists
                            .iter()
                            .enumerate()
                            .map(|(index, list)| self.render_list(index, list, many, cx)),
                    )
                    .children(footer_lines)
                    .into_any_element()
            }
        }
    }
}

/// The bars of a list, always shown while there is something to scroll (docs/PROJECT.md 32.5).
fn scrollbars(table: &Entity<TableState<ListDelegate>>, header: Pixels, cx: &App) -> [Div; 2] {
    let table = table.read(cx);
    let vertical = Scrollbar::vertical(&table.vertical_scroll_handle)
        .viewport_from_layout()
        .mode(ScrollbarMode::Always);
    let horizontal = Scrollbar::horizontal(&table.horizontal_scroll_handle)
        .viewport_from_layout()
        .mode(ScrollbarMode::Always);
    let beside = div()
        .absolute()
        .top(header)
        .right_0()
        .bottom(Scrollbar::width())
        .w(Scrollbar::width());
    let below = div()
        .absolute()
        .left_0()
        .right(Scrollbar::width())
        .bottom_0()
        .h(Scrollbar::width());
    [beside.child(vertical), below.child(horizontal)]
}
