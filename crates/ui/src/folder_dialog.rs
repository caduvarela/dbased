//! The two small dialogs of explorer folders (docs/PROJECT.md 17.2): a folder's name, and
//! the folder a connection goes into. Both follow the Core's answer.

use std::cell::Cell;

use dbased_commands::{ConnectionId, FolderId};
use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
    px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::ButtonVariants as _,
    h_flex,
    input::{Input, InputState, SelectAll},
    list::ListItem,
    v_flex,
};

use crate::{
    client::{self, CommandSink},
    modal,
    state::{FolderSaveStatus, UiState},
    toolbar,
};

const DIALOG_WIDTH: f32 = 360.0;

pub struct FolderNameDialog {
    state: Entity<UiState>,
    sink: CommandSink,
    id: Option<FolderId>,
    /// The connection that goes into the folder being created.
    moving: Option<ConnectionId>,
    name: Entity<InputState>,
    error: Option<String>,
    _observe_state: Subscription,
}

/// Asks for the name of a new folder, or of `id`.
pub fn open_name(
    state: Entity<UiState>,
    sink: CommandSink,
    id: Option<FolderId>,
    moving: Option<ConnectionId>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<FolderNameDialog> {
    state.update(cx, |state, cx| {
        state.reset_folder_dialog();
        cx.notify();
    });
    let current = id.and_then(|id| {
        let folders = state.read(cx).connections.folders();
        let folder = folders.iter().find(|folder| folder.id == id)?;
        Some(folder.name.clone())
    });
    let title = match id {
        Some(_) => crate::i18n::text("folder.rename_title"),
        None => crate::i18n::text("folder.new_title"),
    };
    let dialog = cx.new(|cx| FolderNameDialog::new(state, sink, id, moving, current, window, cx));
    let content = dialog.clone();
    let on_ok = dialog.clone();
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            let content = content.clone();
            window.defer(cx, move |window, cx| {
                content.update(cx, |dialog, cx| dialog.focus_name(window, cx));
            });
        }
        let on_ok = on_ok.clone();
        shell
            .title(title)
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
            .on_ok(move |_, _, cx| {
                // @NOTE: the dialog closes itself once the Core confirms.
                on_ok.update(cx, |dialog, cx| dialog.submit(cx));
                false
            })
            .child(content.clone())
    });
    dialog
}

impl FolderNameDialog {
    fn new(
        state: Entity<UiState>,
        sink: CommandSink,
        id: Option<FolderId>,
        moving: Option<ConnectionId>,
        current: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        if let Some(current) = current {
            name.update(cx, |input, cx| input.set_value(current, window, cx));
        }
        let observe_state = cx.observe_in(&state, window, |dialog, _, window, cx| {
            dialog.state_changed(window, cx);
        });
        Self {
            state,
            sink,
            id,
            moving,
            name,
            error: None,
            _observe_state: observe_state,
        }
    }

    /// Focuses the name with all of it selected, so typing replaces it.
    fn focus_name(&self, window: &mut Window, cx: &mut App) {
        self.name.update(cx, |input, cx| input.focus(window, cx));
        window.dispatch_action(Box::new(SelectAll), cx);
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    fn state_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.state.read(cx).folder_requests.status.clone() {
            FolderSaveStatus::Saved => {
                self.state
                    .update(cx, |state, _| state.reset_folder_dialog());
                window.close_dialog(cx);
            }
            FolderSaveStatus::Failed(message) => {
                self.error = Some(message);
                cx.notify();
            }
            FolderSaveStatus::Idle | FolderSaveStatus::Saving => {}
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        let (id, moving) = (self.id, self.moving);
        let outcome = self.state.update(cx, |state, cx| {
            cx.notify();
            state.save_folder(id, &name, moving)
        });
        match outcome {
            Ok(commands) => {
                self.error = None;
                client::dispatch(&self.sink, &self.state, commands, cx);
            }
            Err(message) => self.error = Some(message),
        }
        cx.notify();
    }
}

impl Render for FolderNameDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let error = self.error.clone().map(|message| {
            div()
                .debug_selector(|| "folder-error".to_string())
                .text_sm()
                .text_color(cx.theme().danger)
                .child(SharedString::from(message))
        });
        let save = crate::focus::button("save-folder", cx)
            .label(crate::i18n::text("common.save"))
            .primary()
            .small()
            .on_click(cx.listener(|dialog, _, _, cx| dialog.submit(cx)));
        let cancel = crate::focus::button("close-folder", cx)
            .label(crate::i18n::text("common.cancel"))
            .outline()
            .small()
            .on_click(|_, window, cx| window.close_dialog(cx));
        modal::answer_from_fields(v_flex())
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_sm().child(crate::i18n::text("folder.name")))
                    .child(Input::new(&self.name)),
            )
            .children(error)
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(cancel)
                    .child(toolbar::tagged("save-folder", save)),
            )
    }
}

/// Where a connection can go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Folder(Option<FolderId>),
    NewFolder,
}

pub struct MoveDialog {
    state: Entity<UiState>,
    sink: CommandSink,
    connection: ConnectionId,
    choices: Vec<(Choice, SharedString)>,
    highlighted: usize,
    focus_handle: FocusHandle,
}

/// Lists the folders `connection` can go into; arrows and `Enter`, or a click, pick one.
pub fn open_move(
    state: Entity<UiState>,
    sink: CommandSink,
    connection: ConnectionId,
    window: &mut Window,
    cx: &mut App,
) {
    let name = state.read(cx).connections.name(connection);
    let title = SharedString::from(tr!("folder.move_title", name = name));
    let dialog = cx.new(|cx| MoveDialog::new(state, sink, connection, cx));
    let content = dialog.clone();
    let on_ok = dialog.clone();
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            let focus = content.read(cx).focus_handle.clone();
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        let on_ok = on_ok.clone();
        shell
            .title(title.clone())
            .w(px(DIALOG_WIDTH))
            .on_ok(move |_, window, cx| {
                on_ok.update(cx, |dialog, cx| dialog.pick(dialog.highlighted, window, cx));
                false
            })
            .child(content.clone())
    });
}

impl MoveDialog {
    fn new(
        state: Entity<UiState>,
        sink: CommandSink,
        connection: ConnectionId,
        cx: &mut Context<Self>,
    ) -> Self {
        let connections = &state.read(cx).connections;
        let current = connections.folder_of(connection);
        let folders = connections.folders().iter();
        let mut choices: Vec<(Choice, SharedString)> = folders
            .map(|folder| (Choice::Folder(Some(folder.id)), folder.name.clone().into()))
            .collect();
        let no_folder = crate::i18n::text("explorer.no_folder");
        choices.push((Choice::Folder(None), no_folder.into()));
        let new_folder = crate::i18n::text("explorer.new_folder_item");
        choices.push((Choice::NewFolder, new_folder.into()));
        let highlighted = choices
            .iter()
            .position(|(choice, _)| *choice == Choice::Folder(current))
            .unwrap_or(0);
        Self {
            state,
            sink,
            connection,
            choices,
            highlighted,
            focus_handle: cx.focus_handle(),
        }
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((choice, _)) = self.choices.get(index) else {
            return;
        };
        let (state, sink, connection) = (self.state.clone(), self.sink.clone(), self.connection);
        match *choice {
            Choice::Folder(folder) => {
                let current = state.read(cx).connections.folder_of(connection);
                if folder != current {
                    let commands = state.update(cx, |state, cx| {
                        cx.notify();
                        state.move_connection(connection, folder, None)
                    });
                    client::dispatch(&sink, &state, commands, cx);
                }
                window.close_dialog(cx);
            }
            Choice::NewFolder => {
                window.close_dialog(cx);
                window.defer(cx, move |window, cx| {
                    open_name(state, sink, None, Some(connection), window, cx);
                });
            }
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.choices.len();
        self.highlighted = match event.keystroke.key.as_str() {
            "up" => (self.highlighted + count - 1) % count,
            "down" => (self.highlighted + 1) % count,
            _ => return,
        };
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for MoveDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = self
            .choices
            .iter()
            .enumerate()
            .map(|(index, (_, name))| {
                let label = div()
                    .debug_selector(move || format!("move-choice-{index}"))
                    .w_full()
                    .child(name.clone());
                ListItem::new(("move-choice", index))
                    .selected(index == self.highlighted)
                    .on_click(cx.listener(move |dialog, _, window, cx| {
                        dialog.pick(index, window, cx);
                    }))
                    .child(label)
            })
            .collect();
        v_flex()
            .key_context(modal::ANSWERS_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key))
            .children(rows)
    }
}
