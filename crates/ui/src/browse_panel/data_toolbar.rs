//! The toolbar of a browse tab: the views, and the actions of the one on screen.

use gpui::{
    Action as _, App, Context, Div, InteractiveElement as _, ParentElement as _, SharedString,
    Styled as _, div,
};
use gpui_component::ActiveTheme as _;
use gpui_kit_assets::IconName;

use super::BrowsePanel;
use crate::{
    actions::ToggleValueViewer,
    registry::{self, ActionId},
    state::DetailView,
    toolbar,
    toolbar_actions::{self, Room, ToolbarAction},
};

impl BrowsePanel {
    /// Reload and the editing actions as icons, and the count of staged changes
    /// (docs/PROJECT.md 13.9). The rarer actions are on the grid's right-click menu.
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let bar = toolbar_actions::bar(cx.entity(), cx, |panel, width, cx| {
            if panel.toolbar_width != width {
                panel.toolbar_width = width;
                cx.notify();
            }
        });
        let (words, words_width) = self.render_view_words(cx);
        // @NOTE: beside the one menu button the words take what is left and wrap in it.
        let with_menu = |bar: Div, words: Div, actions, cx: &App| {
            bar.child(words.flex_1().min_w_0())
                .child(toolbar_actions::menu(actions, cx))
        };
        if self.view(cx) != DetailView::Data {
            let actions = self.details.read(cx).actions(&self.details, cx);
            let room = toolbar_actions::room(self.toolbar_width, words_width, &actions);
            if room == Room::Menu {
                return with_menu(bar, words, actions, cx);
            }
            return bar
                .child(words)
                .child(div().flex_1())
                .child(toolbar_actions::buttons(&actions, room, cx));
        }
        let state = self.state.read(cx);
        let Some(model) = state.browse(self.browse) else {
            return bar.child(words);
        };
        if model.not_loaded.is_some() {
            return bar
                .child(words)
                .child(toolbar::divider(cx))
                .child(self.render_load_button(cx));
        }
        let summary = model.staging.counts();
        let summary = (model.can_edit() && summary.total() > 0).then(|| summary.summary());
        let mut actions = self.data_actions(cx);
        let value = self.value_action();
        let autosize = self.autosize_action(cx);
        let summary_width = summary.as_deref().map_or(0.0, toolbar_actions::text_width);
        // @NOTE: the divider after the words, and the two buttons at the far right.
        let taken = words_width + 9.0 + 64.0 + summary_width;
        let room = toolbar_actions::room(self.toolbar_width, taken, &actions);
        if room == Room::Menu {
            actions.push(value.divided());
            actions.push(autosize);
            return with_menu(bar, words, actions, cx);
        }
        let summary = summary.filter(|_| room == Room::Labels);
        bar.child(words)
            .child(toolbar::divider(cx))
            .child(toolbar_actions::buttons(&actions, room, cx))
            .child(div().flex_1())
            .children(summary.map(|summary| {
                div()
                    .debug_selector(|| "browse-pending".to_string())
                    .text_xs()
                    .text_color(cx.theme().warning)
                    .child(SharedString::from(summary))
            }))
            .child(toolbar_actions::buttons(&[value, autosize], room, cx))
    }

    fn value_action(&self) -> ToolbarAction {
        ToolbarAction::new(
            "browse-show-value",
            IconName::PanelRight,
            registry::tooltip(ActionId::ShowValue),
            |window, cx| window.dispatch_action(ToggleValueViewer.boxed_clone(), cx),
        )
        .enabled(self.has_grid())
    }

    fn autosize_action(&self, cx: &mut Context<Self>) -> ToolbarAction {
        let panel = cx.entity();
        ToolbarAction::new(
            "browse-autosize",
            IconName::MoveHorizontal,
            registry::tooltip(ActionId::AutosizeColumns),
            move |window, cx| {
                panel.update(cx, |panel, cx| panel.autosize_columns(window, cx));
            },
        )
        .enabled(self.has_grid())
    }

    fn data_actions(&self, cx: &mut Context<Self>) -> Vec<ToolbarAction> {
        let state = self.state.read(cx);
        let Some(model) = state.browse(self.browse) else {
            return Vec::new();
        };
        let connection = model.connection;
        let busy = model.is_busy();
        let editable = model.can_edit();
        let can_edit = state.browse_can_edit(self.browse);
        let pending = model.staging.counts().total();
        let can_send = can_edit && pending > 0;
        let can_discard = pending > 0 && !busy;
        let connected = state.browse_answers_clicks(self.browse);
        let panel = cx.entity();
        let reload = if connected {
            let panel = panel.clone();
            ToolbarAction::new(
                "browse-refresh",
                IconName::RefreshCw,
                crate::i18n::text("browse.reload_tooltip"),
                move |window, cx| {
                    panel.update(cx, |panel, cx| panel.refresh_asking(window, cx));
                },
            )
            .enabled(!busy)
        } else {
            let panel = panel.clone();
            ToolbarAction::new(
                "browse-connect",
                IconName::Plug,
                crate::i18n::text("browse.closed_tooltip"),
                move |_, cx| panel.update(cx, |panel, cx| panel.connect(connection, cx)),
            )
            .labelled(crate::i18n::text("common.connect"))
        };
        if !editable {
            return vec![reload];
        }
        // @NOTE: each calls the panel's own method for a button of the grid.
        let edit = |selector, icon, id, act: fn(&mut Self, &mut _, &mut Context<Self>)| {
            let panel = panel.clone();
            ToolbarAction::new(selector, icon, registry::tooltip(id), move |window, cx| {
                panel.update(cx, |panel, cx| act(panel, window, cx));
            })
        };
        let add = edit(
            "browse-add-row",
            IconName::ListPlus,
            ActionId::AddRow,
            Self::add_row,
        );
        let delete = edit(
            "browse-delete-row",
            IconName::ListX,
            ActionId::DeleteRow,
            Self::delete_row,
        );
        let preview = edit(
            "browse-preview",
            IconName::Eye,
            ActionId::PreviewChanges,
            Self::preview_changes,
        );
        let apply = edit(
            "browse-apply",
            IconName::Check,
            ActionId::ApplyChanges,
            Self::apply_changes,
        );
        let discard = edit(
            "browse-discard",
            IconName::Undo2,
            ActionId::DiscardChanges,
            Self::discard_changes,
        );
        vec![
            reload,
            add.enabled(can_edit).divided(),
            delete.enabled(can_edit),
            preview.enabled(can_send).divided(),
            apply
                .labelled(crate::i18n::text("common.apply"))
                .primary(can_send)
                .enabled(can_send),
            discard.enabled(can_discard),
        ]
    }
}
