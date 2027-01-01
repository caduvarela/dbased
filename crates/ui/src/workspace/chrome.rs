//! What surrounds the panels: the title and status bars as cached views, and the dialogs.

use dbased_commands::{ConnectionId, FolderId};
use gpui::{
    Anchor, AnyElement, AnyView, App, AppContext as _, Context, Empty, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, Subscription, WeakEntity,
    Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, TITLE_BAR_HEIGHT,
    button::ButtonVariants as _,
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    tooltip::Tooltip,
};
use gpui_kit_assets::IconName;

use super::Workspace;
use crate::{
    client, connection_dialog, discard_alert, environment, host_key_dialog,
    icons::with_hint,
    look, password_dialog,
    registry::{self, ActionId},
    retry_alert::{self, Asked},
    state::{ConnectionForm, Departure, Retry},
    theme::ThemeChoice,
    toolbar,
};

type DrawBar = fn(&mut Workspace, &mut Window, &mut Context<Workspace>) -> AnyElement;

/// One bar of the workspace as a view of its own. The workspace is drawn on every frame of a
/// scrolling grid or editor; a cached bar is replayed then, and built again only when the
/// workspace notifies or the whole window is refreshed (theme, language, focus, resize).
///
/// @NOTE: so whatever a bar shows must notify the workspace when it changes.
pub(super) struct Bar {
    workspace: WeakEntity<Workspace>,
    draw: DrawBar,
    #[cfg(test)]
    draws: u64,
    _observe_workspace: Subscription,
}

impl Bar {
    fn new(draw: DrawBar, cx: &mut Context<Workspace>) -> Entity<Self> {
        let workspace = cx.entity();
        cx.new(|cx| Self {
            workspace: workspace.downgrade(),
            draw,
            #[cfg(test)]
            draws: 0,
            _observe_workspace: cx.observe(&workspace, |_, _, cx| cx.notify()),
        })
    }
}

impl Render for Bar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.draws += 1;
        }
        let draw = self.draw;
        let content = self
            .workspace
            .update(cx, |workspace, cx| draw(workspace, window, cx));
        div().size_full().children(content.ok())
    }
}

/// The row above the panels and the one below them.
pub(super) struct Bars {
    top: Entity<Bar>,
    status: Entity<Bar>,
}

impl Bars {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        let top = Bar::new(
            |workspace, window, cx| {
                let top = workspace.render_top(window, cx);
                top.unwrap_or_else(|| Empty.into_any_element())
            },
            cx,
        );
        let status = Bar::new(|workspace, _, cx| workspace.render_status_bar(cx), cx);
        Self { top, status }
    }

    pub(super) fn top(&self) -> impl IntoElement + use<> {
        cached(self.top.clone(), TITLE_BAR_HEIGHT)
    }

    pub(super) fn status(&self, cx: &App) -> impl IntoElement + use<> {
        cached(self.status.clone(), look::sizes(cx).status_bar)
    }
}

/// A cached view is laid out without its content, so its size is given here.
fn cached(bar: Entity<Bar>, height: Pixels) -> impl IntoElement {
    let style = StyleRefinement::default()
        .w_full()
        .h(height)
        .flex_shrink_0();
    AnyView::from(bar).cached(style)
}

#[cfg(test)]
impl Workspace {
    /// How many times the title bar and the status bar were built.
    pub fn bar_draws(&self, cx: &gpui::App) -> (u64, u64) {
        (
            self.bars.top.read(cx).draws,
            self.bars.status.read(cx).draws,
        )
    }
}

impl Workspace {
    /// Opens the dialogs the Core's events asked for. Each takes its question, so one is
    /// shown for it, and a later one goes on top.
    pub(super) fn sync_dialogs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let questions = &self.state.read(cx).flow.questions;
        let prompting = questions.password_prompt.is_some();
        let host_key = questions.host_key.is_some();
        if prompting {
            let opened = password_dialog::open(self.state.clone(), self.sink.clone(), window, cx);
            if let Some(dialog) = opened {
                self.password_dialog = dialog.downgrade();
            }
        }
        if !host_key {
            return;
        }
        let question = self
            .state
            .update(cx, |state, _| state.flow.questions.host_key.take());
        if let Some(question) = question {
            host_key_dialog::open(self.state.clone(), self.sink.clone(), question, window, cx);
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
        if confirmation.at_risk.open_transactions > 0 {
            self.ask_to_leave(Departure::Delete(connection), window, cx);
            return;
        }
        let workspace = cx.entity();
        discard_alert::confirm(
            crate::i18n::text("confirm.delete_title"),
            confirmation.message(),
            crate::i18n::text("common.delete"),
            move |_, cx| {
                workspace.update(cx, |workspace, cx| workspace.delete_now(connection, cx));
            },
            window,
            cx,
        );
    }

    pub(super) fn delete_now(&mut self, connection: ConnectionId, cx: &mut Context<Self>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.delete_connection(connection)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    /// Asks before retrying a connection in a weaker mode; confirming changes only that
    /// connection.
    pub fn confirm_retry(
        &mut self,
        connection: ConnectionId,
        retry: Retry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known = self.state.read(cx);
        let Some(server) = known.server_of(connection).cloned() else {
            return;
        };
        let asked = Asked {
            name: known.connections.name(connection),
            host: server.host.clone(),
            port: server.port.to_string(),
            tunnelled: server.ssh.is_some(),
            environment: known
                .connections
                .get(connection)
                .and_then(|known| known.settings.environment.clone()),
        };
        let state = self.state.clone();
        let sink = self.sink.clone();
        retry_alert::open(
            retry,
            asked,
            move |_, cx| {
                let commands = state.update(cx, |state, cx| {
                    cx.notify();
                    state.connect_with(connection, retry, &server)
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
        let button = crate::focus::button("theme-choice", cx)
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
        let cursors = self.render_cursor_count(cx);
        let state = self.state.read(cx);
        let tab_text = state.status_text();
        let mark = state.status_connection().and_then(|connection| {
            let environment = connection.settings.environment.clone()?;
            Some((connection.id, environment, connection.state))
        });
        let notice = state.notice.clone();
        let offer = state.notice_retry();
        let danger = cx.theme().danger;
        let muted = cx.theme().muted_foreground;
        h_flex()
            .h(look::sizes(cx).status_bar)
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
                    .children(mark.map(|(id, environment, state)| {
                        h_flex()
                            .debug_selector(|| "status-environment".to_string())
                            .gap_1()
                            .items_center()
                            .child(environment::marked_icon(
                                "status-connection",
                                id.0,
                                Some(&environment),
                                state,
                                cx,
                            ))
                            .child(environment::environment_name(&environment, cx))
                    }))
                    .child(
                        div()
                            .debug_selector(|| "status-text".to_string())
                            .text_color(muted)
                            .child(SharedString::from(tab_text)),
                    ),
            )
            .children(notice.map(|message| {
                let message = SharedString::from(message);
                let full_message = message.clone();
                h_flex()
                    .id("notice")
                    .debug_selector(|| "notice".to_string())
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
            .children(offer.map(|(connection, retry)| {
                let button = crate::focus::button("retry-connection", cx)
                    .label(retry_alert::action_label(retry))
                    .outline()
                    .xsmall()
                    .on_click(cx.listener(move |workspace, _, window, cx| {
                        workspace.confirm_retry(connection, retry, window, cx);
                    }));
                toolbar::tagged("retry-connection", button)
            }))
            .children(self.render_recovered(cx))
            .children(self.render_session_status(cx))
            .children(self.render_background_text(cx))
            .children(self.render_update_text(cx))
            .child(div().flex_1())
            .children(cursors)
            .children(indentation)
            .child(self.render_theme_button(cx))
            .into_any_element()
    }
}
