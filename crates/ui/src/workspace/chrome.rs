//! What surrounds the dock: the status bar and the dialogs.

use dbased_commands::ConnectionId;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant},
    h_flex,
};

use super::Workspace;
use crate::{
    client, connection_dialog, icons::with_hint, password_dialog, state::ConnectionForm,
    unencrypted_alert,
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
        let Some(confirmation) = self.state.read(cx).delete_confirmation(connection) else {
            return;
        };
        let message = confirmation.message();
        let state = self.state.clone();
        let sink = self.sink.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let state = state.clone();
            let sink = sink.clone();
            alert
                .title("Delete connection")
                .description(message.clone())
                .confirm()
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let commands = state.update(cx, |state, cx| {
                        cx.notify();
                        state.delete_connection(connection)
                    });
                    client::dispatch(&sink, &state, commands, cx);
                    true
                })
        });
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

    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let tab_text = state.status_text();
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
            .child(div().text_color(muted).child(SharedString::from(tab_text)))
            .children(notice.map(|message| {
                h_flex()
                    .id("notice")
                    .gap_2()
                    .text_color(danger)
                    .child(SharedString::from(message))
                    .child(with_hint(
                        "dismiss-notice",
                        "Dismiss",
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
                    .label(unencrypted_alert::ACTION_LABEL)
                    .outline()
                    .xsmall()
                    .on_click(cx.listener(move |workspace, _, window, cx| {
                        workspace.confirm_unencrypted(connection, window, cx);
                    }))
            }))
            .into_any_element()
    }
}
