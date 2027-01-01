//! What to export, the file it goes to, and what happened.

use std::{ops::Range, path::PathBuf};

use dbased_commands::RequestId;
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, UniformListScrollHandle, Window,
    div, px, uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, checkbox::Checkbox, h_flex, scroll::ScrollableElement as _,
    v_flex,
};

use super::{
    FILE_NAME, ShareContent, close_button, footer, line, list_frame, list_height, moved,
    open_dialog, primary_button,
};
use crate::{
    client::{self, CommandSink},
    export_dialog::default_directory,
    state::{ExportRow, ExportSelection, Mark, ShareReply, UiState, kind_label},
    toolbar,
};

const ROW_HEIGHT: f32 = 30.0;

enum Phase {
    Choosing,
    Waiting { path: PathBuf, connections: usize },
    Done { path: PathBuf, connections: usize },
}

pub struct ExportShareDialog {
    state: Entity<UiState>,
    sink: CommandSink,
    selection: ExportSelection,
    highlighted: usize,
    phase: Phase,
    request: Option<RequestId>,
    error: Option<String>,
    scroll: UniformListScrollHandle,
    list_focus: FocusHandle,
    close_focus: FocusHandle,
    _observe_state: Subscription,
}

pub fn open_export(
    state: Entity<UiState>,
    sink: CommandSink,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ExportShareDialog> {
    let dialog = cx.new(|cx| ExportShareDialog::new(state, sink, window, cx));
    open_dialog(dialog.clone(), window, cx);
    dialog
}

impl ExportShareDialog {
    fn new(
        state: Entity<UiState>,
        sink: CommandSink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let selection = ExportSelection::new(&state.read(cx).connections);
        let observe_state = cx.observe_in(&state, window, |dialog, _, window, cx| {
            dialog.state_changed(window, cx);
        });
        cx.on_release(|dialog, cx| {
            let Some(request) = dialog.request else {
                return;
            };
            dialog
                .state
                .update(cx, |state, _| state.share.forget(request));
        })
        .detach();
        Self {
            state,
            sink,
            selection,
            highlighted: 0,
            phase: Phase::Choosing,
            request: None,
            error: None,
            scroll: UniformListScrollHandle::new(),
            list_focus: cx.focus_handle().tab_stop(true),
            close_focus: cx.focus_handle().tab_stop(true),
            _observe_state: observe_state,
        }
    }

    fn state_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.read(cx).share.has_reply() {
            return;
        }
        let reply = self.state.update(cx, |state, _| state.share.take());
        let Phase::Waiting {
            ref path,
            connections,
        } = self.phase
        else {
            return;
        };
        match reply {
            Some(ShareReply::Exported) => {
                self.phase = Phase::Done {
                    path: path.clone(),
                    connections,
                };
                self.close_focus.focus(window, cx);
            }
            Some(ShareReply::Failed(error)) => {
                self.error = Some(crate::i18n::error_message(&error));
                self.phase = Phase::Choosing;
            }
            _ => {}
        }
        cx.notify();
    }

    fn toggle(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Choosing) {
            return;
        }
        self.highlighted = row;
        self.selection.toggle(row);
        self.error = None;
        self.list_focus.focus(window, cx);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "space" {
            self.toggle(self.highlighted, window, cx);
        } else if let Some(row) = moved(key, self.highlighted, self.selection.rows.len()) {
            self.highlighted = row;
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            cx.notify();
        } else {
            return;
        }
        cx.stop_propagation();
    }

    /// Asks the platform where to save, and sends the export there.
    pub fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Choosing) || !self.selection.can_export() {
            return;
        }
        let selection = cx.prompt_for_new_path(&default_directory(), Some(FILE_NAME));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = selection.await else {
                return;
            };
            this.update(cx, |dialog, cx| match answer {
                Ok(Some(path)) => dialog.send(path, cx),
                Ok(None) => {}
                Err(error) => {
                    dialog.error = Some(tr!("share.no_chooser", reason = error));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn send(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let (folders, connections) = self.selection.chosen();
        let count = connections.len();
        let command = self.state.update(cx, |state, _| {
            state.export_connections(path.clone(), folders, connections)
        });
        self.request = self.state.read(cx).share.awaited();
        self.error = None;
        self.phase = Phase::Waiting {
            path,
            connections: count,
        };
        client::dispatch(&self.sink, &self.state, vec![command], cx);
        cx.notify();
    }

    fn render_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        range.map(|row| self.render_row(row, cx)).collect()
    }

    fn render_row(&self, row: usize, cx: &mut Context<Self>) -> AnyElement {
        let toggle = cx.listener(move |dialog, _: &gpui::ClickEvent, window, cx| {
            dialog.toggle(row, window, cx);
        });
        let line = h_flex()
            .id(("export-row", row))
            .debug_selector(move || format!("export-row-{row}"))
            .h(px(ROW_HEIGHT))
            .w_full()
            .px_2()
            .gap_2()
            .items_center()
            .text_sm()
            .on_click(toggle);
        let line = if row == self.highlighted {
            line.bg(cx.theme().list_active)
        } else {
            line
        };
        // @NOTE: the row takes the click and the list takes the keys, so the box does neither.
        let check = |marked: bool| {
            Checkbox::new(("export-check", row))
                .checked(marked)
                .tab_stop(false)
        };
        match self.selection.rows.get(row) {
            Some(ExportRow::Folder(index)) => {
                let folder = &self.selection.folders[*index];
                let mark = folder.mark();
                line.child(check(mark == Mark::All).indeterminate(mark == Mark::Some))
                    .child(name(&folder.name).font_weight(gpui::FontWeight::SEMIBOLD))
                    .into_any_element()
            }
            Some(ExportRow::Connection(index)) => {
                let connection = &self.selection.connections[*index];
                let line = if connection.folder.is_some() {
                    line.pl_8()
                } else {
                    line
                };
                line.child(check(connection.marked))
                    .child(name(&connection.name))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(kind_label(connection.kind)),
                    )
                    .into_any_element()
            }
            None => line.into_any_element(),
        }
    }

    fn render_list(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let count = self.selection.rows.len();
        let height = (px(ROW_HEIGHT) * count as f32).min(list_height(window));
        let rows = uniform_list(
            "export-connections",
            count,
            cx.processor(|dialog: &mut Self, range, _, cx| dialog.render_rows(range, cx)),
        )
        .track_scroll(&self.scroll)
        .h(height)
        .w_full();
        list_frame(&self.list_focus, window, cx)
            .on_key_down(cx.listener(Self::on_key))
            .child(
                div()
                    .relative()
                    .child(rows)
                    .vertical_scrollbar(&self.scroll),
            )
            .into_any_element()
    }

    fn render_choosing(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let note = line(crate::i18n::text("share.password_note"))
            .debug_selector(|| "share-password-note".to_string())
            .text_sm();
        if self.selection.is_empty() {
            return v_flex().child(line(crate::i18n::text("share.nothing_to_export")).text_sm());
        }
        let selected = tr!(
            "share.selected",
            count = self.selection.marked_connections(),
            total = self.selection.total_connections()
        );
        v_flex()
            .gap_2()
            .child(self.render_list(window, cx))
            .child(
                line(selected)
                    .debug_selector(|| "export-selected".to_string())
                    .text_xs()
                    .text_color(muted),
            )
            .child(note)
    }
}

fn name(name: &str) -> Div {
    div()
        .min_w_0()
        .truncate()
        .child(SharedString::from(name.to_string()))
}

impl ShareContent for ExportShareDialog {
    fn title(&self) -> &'static str {
        crate::i18n::text("share.export_title")
    }

    fn first_focus(&self) -> FocusHandle {
        // @NOTE: the Core can answer before the dialog is first drawn.
        if self.selection.is_empty() || matches!(self.phase, Phase::Done { .. }) {
            self.close_focus.clone()
        } else {
            self.list_focus.clone()
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if matches!(self.phase, Phase::Done { .. }) {
            return true;
        }
        self.choose_file(window, cx);
        false
    }

    fn render_footer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let buttons = match &self.phase {
            Phase::Done { path, .. } => {
                let path = path.clone();
                let open = crate::focus::button("share-open-folder", cx)
                    .label(crate::i18n::text("share.open_folder"))
                    .outline()
                    .small()
                    .on_click(move |_, _, cx| cx.reveal_path(&path));
                let close = crate::i18n::text("share.close");
                vec![
                    toolbar::tagged("share-open-folder", open).into_any_element(),
                    close_button(close, &self.close_focus, window, cx),
                ]
            }
            phase => {
                let waiting = matches!(phase, Phase::Waiting { .. });
                let empty = self.selection.is_empty();
                let cancel = if empty {
                    crate::i18n::text("share.close")
                } else {
                    crate::i18n::text("common.cancel")
                };
                let mut buttons = vec![close_button(cancel, &self.close_focus, window, cx)];
                if !empty {
                    let disabled = waiting || !self.selection.can_export();
                    let label = crate::i18n::text("share.export_button");
                    let export = primary_button("share-export", label, disabled, cx).on_click(
                        cx.listener(|dialog, _, window, cx| dialog.choose_file(window, cx)),
                    );
                    buttons.push(toolbar::tagged("share-export", export).into_any_element());
                }
                buttons
            }
        };
        footer(self.error.as_deref(), buttons, cx)
    }
}

impl Render for ExportShareDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.phase {
            Phase::Choosing => self.render_choosing(window, cx),
            Phase::Waiting { .. } => {
                v_flex().child(line(crate::i18n::text("share.exporting")).text_sm())
            }
            Phase::Done { path, connections } => {
                let path = path.display().to_string();
                let message = tr_count!("share.exported", *connections, path = path);
                v_flex().child(
                    line(message)
                        .debug_selector(|| "share-done".to_string())
                        .text_sm(),
                )
            }
        }
    }
}
