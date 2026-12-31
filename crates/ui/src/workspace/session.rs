//! Keeping the saved session up to date (docs/PROJECT.md 18.3): an edit only marks the tab
//! and starts one timer; the text is turned into a string off the UI thread.

use std::{sync::Arc, time::Instant};

use dbased_commands::{
    Command, ErrorKind, Event, RequestId, SavedEditor, SavedPanel, SavedTab, SavedTabId, SavedText,
    SavedWindow, SessionLayout,
};
use gpui::{AppContext as _, Context, Entity, Subscription, Task, Window, WindowBounds, px};
use gpui_component::{
    dock::{DockPlacement, PanelId},
    resizable::{ResizablePanelEvent, ResizableState},
};

use super::{RESULTS_HEIGHT, Workspace};
use crate::{
    client::CommandSink,
    editor_panel::{EditorPanel, TabText},
    state::{ClosedTab, SaveFailure, SendFailure, SessionTracker, TextToSend},
};

mod closed;
mod panes;
mod quit;
mod restore;
mod status;
mod switch;

pub(super) struct Session {
    pub tracker: SessionTracker,
    /// False until a session was restored; without one nothing is saved.
    started: bool,
    timer: Option<(Instant, Task<()>)>,
    sending: Option<Task<()>>,
    /// The `SetSessionSaving` not yet answered, and what it asked for.
    switching: Option<(RequestId, bool)>,
    quitting: Option<quit::Quitting>,
    /// Tabs brought back from a text no list named, until the user dismisses the note.
    recovered: Vec<SavedTabId>,
    pub explorer_size: Entity<ResizableState>,
    pub explorer_width: f32,
    results_height: f32,
}

impl Session {
    pub fn new(explorer_width: f32, cx: &mut Context<Workspace>) -> Self {
        Self {
            tracker: SessionTracker::new(false),
            started: false,
            timer: None,
            sending: None,
            switching: None,
            quitting: None,
            recovered: Vec::new(),
            explorer_size: cx.new(|_| ResizableState::default()),
            explorer_width,
            results_height: RESULTS_HEIGHT,
        }
    }

    pub fn results_height(&self) -> f32 {
        self.results_height
    }
}

/// Follows what changes outside the state: sizes, the window and its focus.
pub(super) fn subscriptions(
    session: &Session,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> [Subscription; 3] {
    let explorer = cx.subscribe_in(
        &session.explorer_size,
        window,
        |workspace, sizes, _: &ResizablePanelEvent, window, cx| {
            let width = sizes.read(cx).sizes().first().map(|width| width.as_f32());
            if let Some(width) = width.filter(|_| workspace.explorer_shown) {
                workspace.session.explorer_width = width;
                workspace.observe_session(window, cx);
            }
        },
    );
    let bounds = cx.observe_window_bounds(window, |workspace, window, cx| {
        workspace.observe_session(window, cx);
    });
    let activation = cx.observe_window_activation(window, |workspace, window, cx| {
        if !window.is_window_active() {
            workspace.save_at_once(window, cx);
        }
    });
    [explorer, bounds, activation]
}

impl Workspace {
    /// Marks what differs from the last look and makes sure a timer will save it.
    pub(super) fn observe_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.session.started {
            return;
        }
        let layout = self.session_layout(window, cx);
        // @NOTE: the dock is dropped with its last result; a new one gets the same height.
        self.session.results_height = layout.results.size;
        let now = cx.background_executor().now();
        self.session.tracker.observe(layout, now);
        self.schedule_save(window, cx);
    }

    /// The text of one tab changed; nothing is copied here.
    pub(super) fn session_text_edited(
        &mut self,
        panel: &Entity<EditorPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.session.started {
            return;
        }
        let (tab, length) = {
            let panel = panel.read(cx);
            (panel.saved_tab(), panel.tab_text(cx).len())
        };
        let now = cx.background_executor().now();
        self.session.tracker.text_changed(tab, length, now);
        self.schedule_save(window, cx);
    }

    fn save_at_once(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.observe_session(window, cx);
        let now = cx.background_executor().now();
        self.session.tracker.schedule.flush(now);
        self.schedule_save(window, cx);
    }

    fn schedule_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(due) = self.session.tracker.due() else {
            return;
        };
        let runs_sooner = self
            .session
            .timer
            .as_ref()
            .is_some_and(|(at, _)| *at <= due);
        if runs_sooner || self.session.quitting.is_some() {
            return;
        }
        let wait = due.saturating_duration_since(cx.background_executor().now());
        let timer = cx.background_executor().timer(wait);
        let task = cx.spawn_in(window, async move |this, cx| {
            timer.await;
            this.update_in(cx, |workspace, window, cx| {
                workspace.session.timer = None;
                workspace.save_if_due(window, cx);
            })
            .ok();
        });
        self.session.timer = Some((due, task));
    }

    fn save_if_due(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if self.session.tracker.due().is_some_and(|due| due <= now) {
            self.save_session(window, cx);
        }
        self.schedule_save(window, cx);
    }

    fn save_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layout = self.session_layout(window, cx);
        let Some(plan) = self.session.tracker.plan(layout) else {
            return;
        };
        let request = self.new_request(cx);
        let sources = self.text_sources(&plan.texts, cx);
        let layout = Box::new(plan.layout.clone());
        self.session.tracker.started(request, plan);
        let texts = cx.background_spawn(async move { saved_texts(sources) });
        let sink = self.sink.clone();
        self.session.sending = Some(cx.spawn_in(window, async move |this, cx| {
            let texts = texts.await;
            this.update_in(cx, |workspace, window, cx| {
                let command = Command::SaveSession {
                    request,
                    layout,
                    texts,
                };
                workspace.send_save(&sink, command, request, window, cx);
            })
            .ok();
        }));
    }

    fn send_save(
        &mut self,
        sink: &CommandSink,
        command: Command,
        request: RequestId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match sink.send(command) {
            Ok(()) => {}
            Err(SendFailure::Full) => {
                let now = cx.background_executor().now();
                self.session.tracker.not_sent(request, now);
                self.schedule_save(window, cx);
            }
            Err(SendFailure::Closed) => {
                let now = cx.background_executor().now();
                self.session
                    .tracker
                    .failed(request, SaveFailure::CoreUnavailable, now);
                cx.notify();
            }
        }
    }

    fn new_request(&mut self, cx: &mut Context<Self>) -> RequestId {
        self.state.update(cx, |state, _| state.new_request())
    }

    /// Where the texts to send are, with the decision about the ones too long to save.
    fn text_sources(&self, tabs: &[SavedTabId], cx: &Context<Self>) -> Vec<(SavedTabId, TabText)> {
        tabs.iter()
            .filter_map(|tab| {
                let text = self.text_of(*tab, cx)?;
                match self.session.tracker.text_to_send(*tab, text.len()) {
                    TextToSend::Whole => Some((*tab, text)),
                    TextToSend::Empty => Some((*tab, TabText::Restored(Arc::from("")))),
                    TextToSend::Nothing => None,
                }
            })
            .collect()
    }

    fn text_of(&self, tab: SavedTabId, cx: &Context<Self>) -> Option<TabText> {
        let open = self
            .editors
            .iter()
            .find(|panel| panel.read(cx).saved_tab() == tab);
        if let Some(panel) = open {
            return Some(panel.read(cx).tab_text(cx));
        }
        let closed = self.session.tracker.closed();
        let closed = closed.iter().find(|closed| closed.editor.id == tab)?;
        Some(TabText::Restored(closed.text.clone()))
    }

    /// Takes the answer of a save or of the setting; false for any other event.
    pub(super) fn session_answered(
        &mut self,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (request, error) = match event {
            Event::RequestCompleted { request } => (*request, None),
            Event::RequestFailed { request, error } => (*request, Some(error)),
            _ => return false,
        };
        if let Some((switching, enabled)) = self.session.switching
            && switching == request
        {
            self.session.switching = None;
            if let Some(error) = error {
                self.saving_switch_failed(enabled, crate::i18n::error_message(error), cx);
            }
            self.schedule_save(window, cx);
            return true;
        }
        if !self.session.tracker.answers(request) {
            return false;
        }
        match error {
            None => {
                self.session.tracker.completed(request);
                self.finish_quitting(request, window, cx);
            }
            Some(error) => {
                let now = cx.background_executor().now();
                let failure = match error.kind {
                    ErrorKind::SessionStorage(problem) => SaveFailure::Storage(problem),
                    _ => SaveFailure::Internal,
                };
                self.session.tracker.failed(request, failure, now);
                match error.kind {
                    ErrorKind::Configuration => self.session.tracker.set_saving(false, now),
                    ErrorKind::Internal => self.session.tracker.forget_what_is_held(),
                    _ => {}
                }
                self.ask_after_failed_quit(request, window, cx);
            }
        }
        self.schedule_save(window, cx);
        cx.notify();
        true
    }

    /// Everything that is saved but the texts.
    pub(crate) fn session_layout(&self, window: &Window, cx: &Context<Self>) -> SessionLayout {
        let state = self.state.read(cx);
        let dock = self.dock.read(cx);
        let order: Vec<PanelId> = [
            DockPlacement::Center,
            DockPlacement::Left,
            DockPlacement::Right,
            DockPlacement::Bottom,
        ]
        .into_iter()
        .filter_map(|placement| dock.layout(placement))
        .flat_map(|tree| tree.panels())
        .collect();
        let active_browse = state.browses.active();
        let mut tabs = Vec::new();
        let mut active = None;
        let mut positions = panes::Positions::new();
        for id in order {
            if let Some(panel) = self
                .editors
                .iter()
                .find(|p| PanelId::from(p.entity_id()) == id)
            {
                let Some(tab) = state.tabs.get(panel.read(cx).tab()) else {
                    continue;
                };
                if active_browse.is_none() && state.tabs.active_id() == Some(tab.id) {
                    active = Some(tabs.len());
                }
                let view = panel.read(cx).editor_view(cx);
                positions.insert(id, tabs.len());
                tabs.push(SavedTab::Editor(SavedEditor {
                    parameters: tab.parameters.saved(),
                    asks_parameters: tab.parameters.asks,
                    id: tab.saved,
                    connection: state.saved_connection_of(tab),
                    number: tab.number,
                    name: tab.name.clone(),
                    file: tab.file.clone(),
                    file_stamp: tab.file_stamp,
                    anchor: view.anchor,
                    cursor: view.cursor,
                    scroll: view.scroll,
                }));
                continue;
            }
            let Some(panel) = self
                .browses
                .iter()
                .find(|p| PanelId::from(p.entity_id()) == id)
            else {
                continue;
            };
            let Some(browse) = state.browse(panel.read(cx).browse()) else {
                continue;
            };
            let Some(connection) = state.saved_connection_of_browse(browse) else {
                continue;
            };
            if active_browse == Some(browse.id) {
                active = Some(tabs.len());
            }
            positions.insert(id, tabs.len());
            tabs.push(SavedTab::Browse {
                connection,
                table: browse.table.clone(),
            });
        }
        SessionLayout {
            tabs,
            active,
            panes: self.saved_panes(&positions, cx),
            closed: self
                .session
                .tracker
                .closed()
                .iter()
                .map(|closed| closed.editor.clone())
                .collect(),
            window: saved_window(window),
            explorer: SavedPanel {
                size: self.session.explorer_width,
                open: self.explorer_shown,
            },
            results: SavedPanel {
                size: dock
                    .dock_size(DockPlacement::Bottom)
                    .map_or(self.session.results_height, |size| size.as_f32()),
                // @NOTE: nothing lets the user close it; a browse tab only hides it.
                open: true,
            },
            viewer: SavedPanel {
                size: state.viewer.width,
                open: state.viewer.open,
            },
            closed_folders: state.explorer.closed_folders(),
            expanded: state.expanded_to_save(),
        }
    }
}

fn saved_window(window: &Window) -> SavedWindow {
    let (bounds, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) => (bounds, true),
    };
    let zero = px(0.0);
    let is_known = bounds.size.width > zero && bounds.size.height > zero;
    SavedWindow {
        bounds: is_known.then(|| {
            (
                bounds.origin.x.as_f32(),
                bounds.origin.y.as_f32(),
                bounds.size.width.as_f32(),
                bounds.size.height.as_f32(),
            )
        }),
        maximized,
    }
}

fn saved_texts(sources: Vec<(SavedTabId, TabText)>) -> Vec<SavedText> {
    sources
        .into_iter()
        .map(|(tab, text)| SavedText {
            tab,
            text: text.to_shared(),
        })
        .collect()
}

/// A closed editor tab as the session keeps it.
fn closed_tab(editor: SavedEditor, text: Arc<str>) -> ClosedTab {
    ClosedTab { editor, text }
}
