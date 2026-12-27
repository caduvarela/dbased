//! The tab of a function or procedure (docs/PROJECT.md 19.1): its DDL and nothing else.

use dbased_commands::{BrowseId, Environment};
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    Styled as _, Subscription, WeakEntity, Window, div, px,
};
use gpui_component::{
    dock::{BasePanel, Panel, PanelEvent, TabGroup},
    h_flex, v_flex,
};

use crate::{
    browse_panel::DetailsPane,
    client::{self, CommandSink},
    environment,
    moved_panel::Placed,
    state::UiState,
    toolbar_actions::{self, Room},
};

pub struct RoutinePanel {
    placed: Placed,
    routine: BrowseId,
    state: Entity<UiState>,
    sink: CommandSink,
    details: Entity<DetailsPane>,
    focus_handle: FocusHandle,
    toolbar_width: Pixels,
    _observe_state: Subscription,
}

impl RoutinePanel {
    pub fn new(
        routine: BrowseId,
        state: Entity<UiState>,
        sink: CommandSink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let details =
            cx.new(|cx| DetailsPane::new(routine, state.clone(), sink.clone(), window, cx));
        let observe_state = cx.observe(&state, |_, _, cx| cx.notify());
        Self {
            routine,
            state,
            sink,
            details,
            focus_handle: cx.focus_handle(),
            placed: Placed::default(),
            toolbar_width: px(0.0),
            _observe_state: observe_state,
        }
    }

    pub fn routine(&self) -> BrowseId {
        self.routine
    }

    pub fn details(&self) -> &Entity<DetailsPane> {
        &self.details
    }

    /// Whether the keyboard is anywhere in this tab.
    pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.details.read(cx).is_focused(window, cx)
            || self.focus_handle.contains_focused(window, cx)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.details
            .update(cx, |details, cx| details.focus(window, cx));
    }

    fn title_text(&self, cx: &App) -> SharedString {
        let routine = self.state.read(cx).browses.routine(self.routine);
        routine
            .map(|open| open.routine.title())
            .unwrap_or_default()
            .into()
    }

    fn environment(&self, cx: &App) -> Option<Environment> {
        let state = self.state.read(cx);
        let connection = state.browses.routine(self.routine)?.connection;
        state
            .connections
            .get(connection)?
            .settings
            .environment
            .clone()
    }
}

impl EventEmitter<PanelEvent> for RoutinePanel {}

impl Focusable for RoutinePanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for RoutinePanel {
    fn panel_name(&self) -> &'static str {
        "routine"
    }

    fn zoomable(&self, _cx: &App) -> bool {
        false
    }

    fn on_added_to(
        &mut self,
        _group: WeakEntity<TabGroup>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.placed.arrived(window, cx);
    }

    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !active {
            return;
        }
        let routine = self.routine;
        let commands = self.state.update(cx, |state, cx| {
            state.browses.set_active(routine);
            cx.notify();
            state.load_shown_view(routine)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
        self.focus(window, cx);
    }

    fn on_removed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let routine = self.routine;
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.close_browse(routine)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }
}

impl Panel for RoutinePanel {
    fn tab_name(&self, cx: &App) -> Option<SharedString> {
        // @NOTE: the dock draws a name as plain text, so a tab with a badge has none.
        if self.environment(cx).is_some() {
            return None;
        }
        Some(self.title_text(cx))
    }

    fn title(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let badge = self
            .environment(cx)
            .map(|environment| environment::tab_badge(&environment, self.routine.0, cx));
        h_flex()
            .gap_1()
            .items_center()
            .children(badge)
            .child(self.title_text(cx))
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for RoutinePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let details = self.details.read(cx);
        let actions = details.actions(&self.details, cx);
        let room = toolbar_actions::room(self.toolbar_width, 0.0, &actions);
        let buttons = match room {
            Room::Menu => toolbar_actions::menu(actions),
            _ => toolbar_actions::buttons(&actions, room, cx),
        };
        let bar = toolbar_actions::bar(cx.entity(), cx, |panel, width, cx| {
            if panel.toolbar_width != width {
                panel.toolbar_width = width;
                cx.notify();
            }
        });
        let bar = bar.child(div().flex_1()).child(buttons);
        let strip = details.render_strip(cx);
        v_flex()
            .size_full()
            .track_focus(&self.focus_handle)
            .child(bar)
            .child(strip)
            .child(div().flex_1().min_h_0().child(self.details.clone()))
    }
}
