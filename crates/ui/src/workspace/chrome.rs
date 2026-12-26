//! What surrounds the panels: the status bar and the dialogs.

use dbased_commands::{ConnectionId, FolderId};
use gpui::{
    Anchor, AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    tooltip::Tooltip,
};
use gpui_kit_assets::IconName;

use super::Workspace;
use crate::{
    client, connection_dialog, discard_alert, environment,
    icons::with_hint,
    password_dialog,
    registry::{self, ActionId},
    state::ConnectionForm,
    theme::ThemeChoice,
    toolbar, unencrypted_alert,
};

impl Workspace {
    /// Opens the dialog the Core's events asked for. One password prompt at a time.
    pub(super) fn sync_dialogs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompting = self.state.read(cx).flow.password_prompt.is_some();
        if !prompting || self.password_dialog.upgrade().is_some() {
            return;
        }
        let opened = password_dialog::open(self.state.clone(), self.sink.clone(), window, cx);
        if let Some(dialog) = opened {
            self.password_dialog = dialog.downgrade();
        }
    }

    /// Opens the connection dialog: a new connection, or `editing`'s settings.
    pub fn open_connection_dialog(
        &mut self,
        editing: Option<ConnectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = match editing {
            None => ConnectionForm::new(),
            Some(connection) => {
                let state = self.state.read(cx);
                let Some(summary) = state.connections.get(connection) else {
                    return;
                };
                ConnectionForm::from_summary(summary)
            }
        };
        self.open_connection_form(form, window, cx);
    }

    /// A new connection that will sit in `folder`.
    pub(super) fn new_connection_in(
        &mut self,
        folder: FolderId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut form = ConnectionForm::new();
        form.folder = Some(folder);
        self.state.update(cx, |state, cx| {
            state.explorer.set_folder_open(folder, true);
            cx.notify();
        });
        self.open_connection_form(form, window, cx);
    }

    fn open_connection_form(
        &mut self,
        form: ConnectionForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog =
            connection_dialog::open(self.state.clone(), self.sink.clone(), form, window, cx);
        self.connection_dialog = dialog.downgrade();
    }

    /// Asks before deleting; confirming closes the connection's tabs and deletes it.
    pub fn confirm_delete(
        &mut self,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_open_edits(Some(connection), window, cx);
        let Some(confirmation) = self.state.read(cx).delete_confirmation(connection) else {
            return;
        };
        let state = self.state.clone();
        let sink = self.sink.clone();
        discard_alert::confirm(
            crate::i18n::text("confirm.delete_title"),
            confirmation.message(),
            crate::i18n::text("common.delete"),
            move |_, cx| {
                let commands = state.update(cx, |state, cx| {
                    cx.notify();
                    state.delete_connection(connection)
                });
                client::dispatch(&sink, &state, commands, cx);
            },
            window,
            cx,
        );
    }

    /// Asks before retrying a connection without TLS; confirming changes only that connection.
    pub fn confirm_unencrypted(
        &mut self,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.state.read(cx).connections.name(connection);
        let state = self.state.clone();
        let sink = self.sink.clone();
        unencrypted_alert::open(
            &name,
            move |_, cx| {
                let commands = state.update(cx, |state, cx| {
                    cx.notify();
                    state.connect_unencrypted(connection)
                });
                client::dispatch(&sink, &state, commands, cx);
            },
            window,
            cx,
        );
    }

    fn render_theme_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let icon = if cx.theme().is_dark() {
            IconName::Moon
        } else {
            IconName::Sun
        };
        let current = self.settings.theme;
        let workspace = cx.weak_entity();
        let button = Button::new("theme-choice")
            .icon(icon)
            .xsmall()
            .ghost()
            .tooltip(registry::tooltip(ActionId::ToggleTheme))
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |mut menu, _, _| {
                for choice in ThemeChoice::ALL {
                    let workspace = workspace.clone();
                    let item = PopupMenuItem::new(choice.label())
                        .checked(choice == current)
                        .on_click(move |_, window, cx| {
                            workspace
                                .update(cx, |workspace, cx| {
                                    workspace.choose_theme(choice, window, cx);
                                })
                                .ok();
                        });
                    menu = menu.item(item);
                }
                menu
            });
        toolbar::tagged("theme-choice", button)
    }

    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let indentation = self.render_indentation(cx);
        let state = self.state.read(cx);
        let tab_text = state.status_text();
        let environment = state
            .status_connection()
            .and_then(|connection| connection.settings.environment.clone());
        let notice = state.notice.clone();
        let offer = state.notice_offer;
        let danger = cx.theme().danger;
        let muted = cx.theme().muted_foreground;
        h_flex()
            .h(px(24.0))
            .px_3()
            .gap_3()
            .flex_shrink_0()
            .items_center()
            .text_xs()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().status_bar)
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .children(environment.map(|environment| {
                        environment::status_badge(&environment, cx)
                            .debug_selector(|| "status-environment".to_string())
                    }))
                    .child(div().text_color(muted).child(SharedString::from(tab_text))),
            )
            .children(notice.map(|message| {
                let message = SharedString::from(message);
                let full_message = message.clone();
                h_flex()
                    .id("notice")
                    .min_w_0()
                    .gap_2()
                    .text_color(danger)
                    // @NOTE: a notice with file paths is wider than the window.
                    .tooltip(move |window, cx| {
                        let message = full_message.clone();
                        Tooltip::element(move |_, _| div().max_w(px(640.0)).child(message.clone()))
                            .build(window, cx)
                    })
                    .child(div().min_w_0().truncate().child(message))
                    .child(with_hint(
                        "dismiss-notice",
                        crate::i18n::text("common.dismiss"),
                        div().cursor_pointer().child("×"),
                    ))
                    .on_click(cx.listener(|workspace, _, _, cx| {
                        workspace.state.update(cx, |state, cx| {
                            state.dismiss_notice();
                            cx.notify();
                        });
                    }))
            }))
            .children(offer.map(|connection| {
                Button::new("connect-unencrypted")
                    .label(unencrypted_alert::action_label())
                    .outline()
                    .xsmall()
                    .on_click(cx.listener(move |workspace, _, window, cx| {
                        workspace.confirm_unencrypted(connection, window, cx);
                    }))
            }))
            .children(self.render_recovered(cx))
            .children(self.render_session_status(cx))
            .child(div().flex_1())
            .children(indentation)
            .child(self.render_theme_button(cx))
            .into_any_element()
    }
}
