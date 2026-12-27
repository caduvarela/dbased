//! The tabs of the connection dialog, their keyboard and where errors send the focus.

use dbased_commands::{DatabaseKind, Environment};
use gpui::{
    AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement as _,
    KeyDownEvent, ParentElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, h_flex,
    tab::{Tab, TabBar},
    v_flex,
};

use super::ConnectionDialog;
use crate::{environment, state::FormErrors};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DialogTab {
    #[default]
    Connection,
    /// Absent for a database file.
    Ssh,
    Environment,
}

/// The SSH server's name in the tab label, cut so that the three labels fit.
const SHOWN_SERVER: usize = 18;

impl DialogTab {
    fn of(kind: DatabaseKind) -> &'static [Self] {
        match kind {
            DatabaseKind::Sqlite => &[Self::Connection, Self::Environment],
            DatabaseKind::Postgres | DatabaseKind::MySql => {
                &[Self::Connection, Self::Ssh, Self::Environment]
            }
        }
    }
}

impl ConnectionDialog {
    /// Shows `tab` with the focus on the tab strip, so it is never left on a hidden field.
    pub fn show_tab(&mut self, tab: DialogTab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        if !self.tabs_focus.contains_focused(window, cx) {
            self.focus_strip(window, cx);
        }
        cx.notify();
    }

    /// The strip's own stop is the library's, on the chosen tab.
    ///
    /// @NOTE: the focus goes on to it, or the next Tab would stop on the strip once more.
    /// Two frames: the library moves its stop to the new tab while drawing the first.
    fn focus_strip(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs_focus.focus(window, cx);
        let strip = self.tabs_focus.clone();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                if strip.is_focused(window) {
                    window.focus_next(cx);
                }
            });
        });
    }

    #[cfg(test)]
    pub fn tab(&self) -> DialogTab {
        self.tab
    }

    fn tabs_shown(&self) -> &'static [DialogTab] {
        DialogTab::of(self.form.kind)
    }

    fn position(&self) -> usize {
        let shown = self.tabs_shown();
        shown.iter().position(|tab| *tab == self.tab).unwrap_or(0)
    }

    /// The arrows show the neighbour, stopping at the ends. The library's tab list would
    /// only move the focus, and goes round.
    fn tab_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.tabs_shown().len() - 1;
        let target = match event.keystroke.key.as_str() {
            "left" => self.position().saturating_sub(1),
            "right" => (self.position() + 1).min(last),
            _ => return,
        };
        let on_a_tab = !self.tabs_focus.is_focused(window);
        // @NOTE: from a tab, the library moves the focus to the neighbour after this.
        if !on_a_tab || target == self.position() {
            cx.stop_propagation();
        }
        self.show_tab(self.tabs_shown()[target], window, cx);
    }

    /// `Ctrl+Tab` and `Ctrl+Shift+Tab`, from anywhere in the dialog.
    pub(super) fn cycle_tab(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "tab" || !event.keystroke.modifiers.control {
            return;
        }
        cx.stop_propagation();
        let shown = self.tabs_shown();
        let step = if event.keystroke.modifiers.shift {
            shown.len() - 1
        } else {
            1
        };
        let target = shown[(self.position() + step) % shown.len()];
        self.show_tab(target, window, cx);
        if target == DialogTab::Connection {
            self.focus_first(window, cx);
        }
    }

    /// Shows the tab with something to fix, preferring the one in view, and focuses the
    /// first field there that is wrong.
    pub(super) fn reveal_errors(
        &mut self,
        errors: &FormErrors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let connection = [
            (errors.name, &self.name),
            (errors.host, &self.host),
            (errors.port, &self.port),
            (errors.user, &self.user),
            (errors.ca_file, &self.ca_file),
            (errors.path, &self.path),
        ]
        .into_iter()
        .find_map(|(error, input)| error.map(|_| input.clone()));
        let ssh = [
            (errors.ssh.host, &self.ssh.host),
            (errors.ssh.port, &self.ssh.port),
            (errors.ssh.key_file, &self.ssh.key_file),
        ]
        .into_iter()
        .find_map(|(error, input)| error.map(|_| input.clone()));
        let environment = errors.environment.map(|_| self.custom_name.clone());
        let wrong = [
            (DialogTab::Connection, connection),
            (DialogTab::Ssh, ssh),
            (DialogTab::Environment, environment),
        ];
        let in_view = wrong
            .iter()
            .find(|(tab, input)| *tab == self.tab && input.is_some());
        let first = in_view.or_else(|| wrong.iter().find(|(_, input)| input.is_some()));
        let Some((tab, Some(input))) = first.cloned() else {
            return;
        };
        self.tab = tab;
        let handle = input.focus_handle(cx);
        handle.focus(window, cx);
    }

    /// The environment as the form stands, unless a custom one has no name yet.
    fn named_environment(&self, cx: &App) -> Option<Environment> {
        let mut form = self.form.clone();
        form.custom_name = self.custom_name.read(cx).value().to_string();
        form.chosen_environment().filter(|environment| {
            !matches!(environment, Environment::Custom { name, .. } if name.is_empty())
        })
    }

    /// The SSH server, once the connection goes through one.
    fn named_server(&self, cx: &App) -> Option<String> {
        let form = self.collect(cx);
        let server = form.ssh.host.trim();
        if !form.ssh.enabled || server.is_empty() {
            return None;
        }
        let mut shown: String = server.chars().take(SHOWN_SERVER).collect();
        if server.chars().count() > SHOWN_SERVER {
            shown.push('…');
        }
        Some(shown)
    }

    fn tab_of(&self, tab: DialogTab, cx: &App) -> Tab {
        let (text, selector) = match tab {
            DialogTab::Connection => (crate::i18n::text("form.tab_connection"), "tab-connection"),
            DialogTab::Ssh => ("SSH", "tab-ssh"),
            DialogTab::Environment => (
                crate::i18n::text("environment.field"),
                "tab-environment-settings",
            ),
        };
        let server = (tab == DialogTab::Ssh)
            .then(|| self.named_server(cx))
            .flatten();
        let environment = (tab == DialogTab::Environment)
            .then(|| self.named_environment(cx))
            .flatten();
        let label = h_flex()
            .debug_selector(move || selector.to_string())
            .gap_1()
            .items_center()
            .child(text)
            .when_some(server, |label, server| label.child("·").child(server))
            .when_some(environment, |label, environment| {
                label
                    .child("·")
                    .child(environment::environment_badge(&environment, cx))
            });
        Tab::new().child(label)
    }

    pub(super) fn render_tab_strip(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let bar = TabBar::new("connection-tabs")
            .underline()
            .selected_index(self.position())
            .children(self.tabs_shown().iter().map(|tab| self.tab_of(*tab, cx)))
            .on_click(cx.listener(|dialog, index: &usize, window, cx| {
                if let Some(tab) = dialog.tabs_shown().get(*index) {
                    dialog.show_tab(*tab, window, cx);
                }
            }));
        let ring = cx.theme().ring;
        let ringed =
            window.last_input_was_keyboard() && self.tabs_focus.contains_focused(window, cx);
        let border = if ringed {
            ring
        } else {
            gpui::transparent_black()
        };
        div()
            .track_focus(&self.tabs_focus)
            .capture_key_down(cx.listener(Self::tab_key))
            .border_1()
            .border_color(border)
            .rounded(cx.theme().radius)
            // @NOTE: room for the ring without moving the tabs off the fields' edge.
            .px_1()
            .mx(px(-5.))
            .child(bar)
            .into_any_element()
    }

    /// The panels take the same place and the hidden ones still give their size, so switching
    /// tabs does not move the buttons. What is hidden is not painted, clicked or focused.
    pub(super) fn render_panels(&self, errors: &FormErrors, cx: &mut Context<Self>) -> AnyElement {
        let mut panels: Vec<_> = self
            .tabs_shown()
            .iter()
            .map(|tab| {
                let panel = match tab {
                    DialogTab::Connection => self.render_connection_panel(errors, cx),
                    DialogTab::Ssh => self.render_ssh_panel(errors, cx),
                    DialogTab::Environment => self.render_environment_fields(errors, cx),
                };
                (*tab, panel)
            })
            .collect();
        // @NOTE: painted last, the shown panel lies over the hidden ones.
        panels.sort_by_key(|(tab, _)| *tab == self.tab);
        let mut grid = div().grid().grid_cols(1);
        for (tab, panel) in panels {
            let cell = v_flex().col_start(1).row_start(1).min_w_0().child(panel);
            grid = grid.child(cell.when(tab != self.tab, |cell| cell.invisible()));
        }
        grid.into_any_element()
    }
}
