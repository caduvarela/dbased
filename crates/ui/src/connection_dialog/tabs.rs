//! The two tabs of the connection dialog, their keyboard and where errors send the focus.

use dbased_commands::Environment;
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
use crate::{environment, modal, state::FormErrors};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DialogTab {
    #[default]
    Connection,
    Environment,
}

impl DialogTab {
    const ALL: [Self; 2] = [Self::Connection, Self::Environment];

    fn index(self) -> usize {
        match self {
            Self::Connection => 0,
            Self::Environment => 1,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Connection => Self::Environment,
            Self::Environment => Self::Connection,
        }
    }
}

impl ConnectionDialog {
    /// Shows `tab` with the focus on the tab strip, so it is never left on a hidden field.
    pub fn show_tab(&mut self, tab: DialogTab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        self.tabs_focus.focus(window, cx);
        cx.notify();
    }

    #[cfg(test)]
    pub fn tab(&self) -> DialogTab {
        self.tab
    }

    fn tab_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let target = match event.keystroke.key.as_str() {
            "left" => DialogTab::Connection,
            "right" => DialogTab::Environment,
            _ => return,
        };
        cx.stop_propagation();
        self.show_tab(target, window, cx);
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
        let target = self.tab.other();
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
            (errors.path, &self.path),
        ]
        .into_iter()
        .find_map(|(error, input)| error.map(|_| input.clone()));
        let environment = errors.environment.map(|_| self.custom_name.clone());
        let (shown, hidden) = match self.tab {
            DialogTab::Connection => (connection, environment),
            DialogTab::Environment => (environment, connection),
        };
        let input = match (shown, hidden) {
            (Some(input), _) => input,
            (None, Some(input)) => {
                self.tab = self.tab.other();
                input
            }
            (None, None) => return,
        };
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

    fn tab_of(&self, tab: DialogTab, cx: &App) -> Tab {
        let text = match tab {
            DialogTab::Connection => crate::i18n::text("form.tab_connection"),
            DialogTab::Environment => crate::i18n::text("environment.field"),
        };
        let selector = match tab {
            DialogTab::Connection => "tab-connection",
            DialogTab::Environment => "tab-environment-settings",
        };
        let environment = match tab {
            DialogTab::Connection => None,
            DialogTab::Environment => self.named_environment(cx),
        };
        let label = h_flex()
            .debug_selector(move || selector.to_string())
            .gap_1()
            .items_center()
            .child(text)
            .when_some(environment, |label, environment| {
                label
                    .child("·")
                    .child(environment::environment_badge(&environment, cx))
            });
        Tab::new().child(label)
    }

    pub(super) fn render_tab_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let bar = TabBar::new("connection-tabs")
            .underline()
            .selected_index(self.tab.index())
            .children(DialogTab::ALL.map(|tab| self.tab_of(tab, cx)))
            .on_click(cx.listener(|dialog, index: &usize, window, cx| {
                if let Some(tab) = DialogTab::ALL.get(*index) {
                    dialog.show_tab(*tab, window, cx);
                }
            }));
        let ring = cx.theme().ring;
        div()
            .key_context(modal::ANSWERS_CONTEXT)
            .track_focus(&self.tabs_focus)
            .on_key_down(cx.listener(Self::tab_key))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(move |strip| strip.border_color(ring))
            .rounded(cx.theme().radius)
            // @NOTE: room for the ring without moving the tabs off the fields' edge.
            .px_1()
            .mx(px(-5.))
            .child(bar)
            .into_any_element()
    }

    /// Both panels take the same place and the hidden one still gives its size, so switching
    /// tabs does not move the buttons. What is hidden is not painted, clicked or focused.
    pub(super) fn render_panels(&self, errors: &FormErrors, cx: &mut Context<Self>) -> AnyElement {
        let connection = self.render_connection_panel(errors, cx);
        let environment = self.render_environment_fields(errors, cx);
        let mut panels = [
            (DialogTab::Connection, connection),
            (DialogTab::Environment, environment),
        ];
        // @NOTE: painted last, the shown panel lies over the hidden one.
        panels.sort_by_key(|(tab, _)| *tab == self.tab);
        let mut grid = div().grid().grid_cols(1);
        for (tab, panel) in panels {
            let cell = v_flex().col_start(1).row_start(1).min_w_0().child(panel);
            grid = grid.child(cell.when(tab != self.tab, |cell| cell.invisible()));
        }
        grid.into_any_element()
    }
}
