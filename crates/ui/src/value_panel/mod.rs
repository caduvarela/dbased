//! The value viewer (docs/PROJECT.md Part 23): one panel beside a grid that shows the value of
//! its active cell. It only reads, and always says what it did to show what it shows.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dbased_commands::{BrowseId, ResultId};
use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, RenderImage, Subscription, Task,
    UniformListScrollHandle, Window, px,
};
use gpui_component::input::EditorState;

use crate::{
    client::CommandSink,
    grid::Grid,
    state::{UiState, ValueFollow},
    value_view::present::{Language, ViewAs},
};

mod actions;
mod body;
mod follow;
#[cfg(test)]
mod probe;
mod render;
mod slot;
mod target;
mod words;

#[cfg(test)]
pub use actions::CopyWhat;
pub use slot::{Host, ViewerSlot};

/// The key context of the panel, deeper than the workspace's so that Escape comes here first.
pub const VALUE_PANEL_CONTEXT: &str = "ValuePanel";

/// Which grid the panel follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Result(ResultId),
    Browse(BrowseId),
}

/// The "View as" chosen per column, kept by the grid's tab while it is open.
pub type Choices = Rc<RefCell<HashMap<(ResultId, u32), ViewAs>>>;

pub struct ValuePanel {
    source: Source,
    grid: Entity<Grid>,
    state: Entity<UiState>,
    sink: CommandSink,
    choices: Choices,
    follow: ValueFollow,
    /// Of the active cell; it moves on before the content does.
    header: Option<target::Header>,
    /// The value in memory, of the cell last answered.
    loaded: Option<follow::Loaded>,
    /// What is on screen.
    shown: Option<follow::Shown>,
    /// The stored text or hex, exactly.
    stored: bool,
    /// How many levels of JSON inside strings the user opened in this cell.
    json_level: u8,
    /// The user asked for all of a value longer than what is loaded by itself.
    load_all: bool,
    error: Option<String>,
    /// Said after a copy, until the cell changes.
    note: Option<String>,
    timers: Vec<Task<()>>,
    is_slow: bool,
    job: follow::Job,
    editor: Entity<EditorState>,
    language: Language,
    image: Option<std::sync::Arc<RenderImage>>,
    hex_scroll: UniformListScrollHandle,
    /// Of the body, as last drawn.
    width: gpui::Pixels,
    /// Save as soon as the value is here: the menu was used with the panel closed.
    save_when_shown: bool,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
    /// Times drawn, to hold the budget of 23.9 in tests.
    #[cfg(test)]
    renders: usize,
}

impl ValuePanel {
    pub fn new(
        source: Source,
        grid: Entity<Grid>,
        state: Entity<UiState>,
        sink: CommandSink,
        choices: Choices,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .folding(true)
                .soft_wrap(true)
                .searchable(true)
                .language("text")
        });
        let observe_state = cx.observe_in(&state, window, |panel, _, window, cx| {
            panel.sync(window, cx);
        });
        let observe_grid = cx.observe_in(&grid, window, |panel, _, window, cx| {
            panel.sync(window, cx);
        });
        let release = cx.on_release(|panel, cx| {
            if let Some(image) = panel.image.take() {
                cx.drop_image(image, None);
            }
        });
        let mut panel = Self {
            source,
            grid,
            state,
            sink,
            choices,
            follow: ValueFollow::default(),
            header: None,
            loaded: None,
            shown: None,
            stored: false,
            json_level: 0,
            load_all: false,
            error: None,
            note: None,
            timers: Vec::new(),
            is_slow: false,
            job: follow::Job::default(),
            editor,
            language: Language::Plain,
            image: None,
            hex_scroll: UniformListScrollHandle::new(),
            width: px(crate::state::VIEWER_WIDTH),
            save_when_shown: false,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![observe_state, observe_grid, release],
            #[cfg(test)]
            renders: 0,
        };
        panel.sync(window, cx);
        panel
    }

    /// Puts the keyboard in the panel.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if self.shows_text() {
            self.editor.focus_handle(cx).focus(window, cx);
        } else {
            self.focus_handle.focus(window, cx);
        }
    }

    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus_handle.contains_focused(window, cx)
    }

    /// Gives the keyboard back to the grid.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.grid.focus_handle(cx).focus(window, cx);
    }

    /// Frees what is on the graphics card before the panel goes.
    pub fn release_image(&mut self, window: &mut Window) {
        if let Some(image) = self.image.take() {
            window.drop_image(image).ok();
        }
    }
}

impl Focusable for ValuePanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
