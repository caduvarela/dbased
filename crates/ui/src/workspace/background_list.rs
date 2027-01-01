//! What runs in the background (docs/PROJECT.md 33.4): the text in the status bar, there
//! only when there is something to say, and the list it opens.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use dbased_commands::{Command, TabId};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Render, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{ActiveTheme as _, Sizable as _, button::ButtonVariants as _, h_flex, v_flex};

use super::{Workspace, tab_cycle};
use crate::{
    actions::{
        BACKGROUND_CONTEXT, CancelTask, CloseBackgroundTasks, GoToTask, NextTask, OpenTaskFolder,
        PreviousTask, ShowBackgroundTasks,
    },
    client::{self, CommandSink},
    editor_panel::QUIET_CANCEL,
    look,
    state::{
        ExportJob, ExportPhase, UiState,
        background::{Place, Summary, TaskKey, TaskKind, TaskPhase, duration_text},
        format_bytes,
        updates::Stage,
    },
    toolbar,
};

const WIDTH: f32 = 460.0;
const MAX_HEIGHT: f32 = 360.0;
/// How often the open list counts its seconds.
const TICK: Duration = Duration::from_secs(1);

/// What the workspace keeps of the background tasks.
#[derive(Default)]
pub(super) struct Background {
    pub(super) open: Option<OpenList>,
    /// Waits for the next running task to be old enough to be said.
    wake: Option<(Instant, Task<()>)>,
}

pub(super) struct OpenList {
    pub(super) list: Entity<BackgroundList>,
    _follow: Subscription,
}

pub enum BackgroundListEvent {
    /// Closes the list, and gives the keyboard back.
    Close,
    GoTo(Place),
}

/// The list itself, a view of its own so that it can count seconds while it is open.
pub struct BackgroundList {
    state: Entity<UiState>,
    sink: CommandSink,
    focus_handle: FocusHandle,
    previous_focus: Option<FocusHandle>,
    /// The id of the line the keys act on; the first one while `None`.
    highlighted: Option<u64>,
    scroll: ScrollHandle,
    #[cfg(test)]
    draws: u64,
    _tick: Task<()>,
}

impl EventEmitter<BackgroundListEvent> for BackgroundList {}

impl Focusable for BackgroundList {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// One line as it is drawn.
struct Line {
    id: u64,
    title: String,
    time: String,
    /// What happened or happens, under the title.
    details: Vec<(String, Tone)>,
    notes: Vec<String>,
    place: Place,
    muted: bool,
    cancel: Option<&'static str>,
    can_give_up: bool,
    folder: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone, Copy)]
enum Tone {
    Plain,
    Warning,
    Danger,
}

impl BackgroundList {
    fn new(state: Entity<UiState>, sink: CommandSink, cx: &mut Context<Self>) -> Self {
        let tick = cx.spawn(async move |list, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if list.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        Self {
            state,
            sink,
            focus_handle: cx.focus_handle(),
            previous_focus: None,
            highlighted: None,
            scroll: ScrollHandle::new(),
            #[cfg(test)]
            draws: 0,
            _tick: tick,
        }
    }

    #[cfg(test)]
    pub fn draws(&self) -> u64 {
        self.draws
    }

    fn lines(&self, cx: &App) -> Vec<Line> {
        let now = cx.background_executor().now();
        let state = self.state.read(cx);
        let delay = state.background_rules().delay;
        let tasks = state.background.listed(now, delay);
        tasks
            .into_iter()
            .map(|task| {
                let kind = task.kind.label();
                let title = match task.at.is_empty() {
                    true => kind.to_string(),
                    false => format!("{kind} · {}", task.at),
                };
                let job = match task.key {
                    TaskKey::Export(request) => {
                        let jobs = state.exports.jobs();
                        jobs.iter().find(|job| job.request == request)
                    }
                    _ => None,
                };
                let waiting = matches!(task.kind, TaskKind::Query | TaskKind::LoadAll)
                    && task
                        .cancelling_for(now)
                        .is_some_and(|waited| waited >= QUIET_CANCEL)
                    && task.phase == TaskPhase::Cancelling;
                let mut details = Vec::new();
                if let Stage::Downloading { bytes, total, .. } = state.updates.stage
                    && task.kind == TaskKind::Update
                    && task.phase == TaskPhase::Running
                {
                    details.push((progress_text(bytes, total), Tone::Plain));
                }
                match job {
                    Some(job) => details.push((job.message(), export_tone(job))),
                    None => match &task.phase {
                        TaskPhase::Failed(reason) => details.push((reason.clone(), Tone::Danger)),
                        TaskPhase::Cancelled => {
                            details.push((tr!("background.cancelled"), Tone::Plain));
                        }
                        TaskPhase::Cancelling if !waiting => {
                            details.push((tr!("background.cancelling"), Tone::Plain));
                        }
                        _ => {}
                    },
                }
                if waiting {
                    let mut text = tr!("cancel_wait.waiting");
                    let in_transaction = match task.place {
                        Place::Tab(tab) => state.tab_in_transaction(tab),
                        _ => false,
                    };
                    if in_transaction {
                        text = format!("{text} {}", tr!("cancel_wait.loses_work"));
                    }
                    details.push((text, Tone::Warning));
                }
                let cancel = task.can_be_cancelled().then(|| match task.kind {
                    TaskKind::Export => crate::i18n::text("export.cancel_tooltip"),
                    _ => crate::i18n::text("background.cancel_tooltip"),
                });
                Line {
                    id: task.id,
                    title,
                    time: duration_text(task.elapsed(now)),
                    details,
                    notes: job.map(ExportJob::note_lines).unwrap_or_default(),
                    place: task.place,
                    muted: task.is_over(),
                    cancel,
                    can_give_up: waiting,
                    folder: job
                        .filter(|job| job.phase == ExportPhase::Completed)
                        .map(|job| job.path.clone()),
                }
            })
            .collect()
    }

    /// The highlighted line, else the first.
    fn current<'a>(&self, lines: &'a [Line]) -> Option<(usize, &'a Line)> {
        let found = lines
            .iter()
            .position(|line| Some(line.id) == self.highlighted);
        let index = found.unwrap_or_default();
        lines.get(index).map(|line| (index, line))
    }

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let lines = self.lines(cx);
        let Some((index, _)) = self.current(&lines) else {
            return;
        };
        let next = match down {
            true => (index + 1).min(lines.len() - 1),
            false => index.saturating_sub(1),
        };
        self.highlighted = Some(lines[next].id);
        self.scroll.scroll_to_item(next);
        cx.notify();
    }

    fn send(&self, cx: &mut Context<Self>, intent: impl FnOnce(&mut UiState) -> Vec<Command>) {
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            intent(state)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
    }

    fn cancel(&mut self, id: u64, cx: &mut Context<Self>) {
        self.send(cx, |state| state.cancel_task(id));
    }

    /// `Delete`: cancels what runs, and forgets what ended.
    fn cancel_or_remove(&mut self, cx: &mut Context<Self>) {
        let lines = self.lines(cx);
        let Some((index, line)) = self.current(&lines) else {
            return;
        };
        let (id, over) = (line.id, line.muted);
        if !over {
            self.cancel(id, cx);
            return;
        }
        let neighbour = lines.get(index + 1).or_else(|| {
            let above = index.checked_sub(1)?;
            lines.get(above)
        });
        self.highlighted = neighbour.map(|line| line.id);
        self.state.update(cx, |state, cx| {
            state.remove_task(id);
            cx.notify();
        });
        cx.notify();
    }

    fn go(&mut self, _: &GoToTask, window: &mut Window, cx: &mut Context<Self>) {
        // @NOTE: a focused button of the list takes its own Enter.
        if !self.focus_handle.is_focused(window) {
            cx.propagate();
            return;
        }
        let lines = self.lines(cx);
        if let Some((_, line)) = self.current(&lines)
            && line.place != Place::Nowhere
        {
            cx.emit(BackgroundListEvent::GoTo(line.place));
        }
    }

    fn open_folder(&mut self, cx: &mut Context<Self>) {
        let lines = self.lines(cx);
        let folder = self
            .current(&lines)
            .and_then(|(_, line)| line.folder.as_deref());
        if let Some(folder) = folder {
            cx.reveal_path(folder);
        }
    }

    fn render_line(&self, line: Line, current: bool, cx: &Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let (id, place) = (line.id, line.place);
        let title_color = match line.muted {
            true => theme.muted_foreground,
            false => theme.popover_foreground,
        };
        let selector = format!("background-line:{}", line.title);
        let time_selector = format!("background-time:{}", line.time);
        let mut buttons = h_flex().flex_shrink_0().gap_1();
        if let Some(tooltip) = line.cancel {
            let cancel = crate::focus::button(("background-cancel", id), cx)
                .label(crate::i18n::text("common.cancel"))
                .tooltip(tooltip)
                .xsmall()
                .ghost()
                .on_click(cx.listener(move |list, _, _, cx| {
                    cx.stop_propagation();
                    list.cancel(id, cx);
                }));
            buttons = buttons.child(toolbar::tagged("background-cancel", cancel));
        }
        if line.can_give_up {
            let give_up = crate::focus::button(("background-give-up", id), cx)
                .label(crate::i18n::text("cancel_wait.give_up"))
                .xsmall()
                .outline()
                .on_click(cx.listener(move |list, _, _, cx| {
                    cx.stop_propagation();
                    list.send(cx, |state| state.give_up_task(id));
                }));
            buttons = buttons.child(toolbar::tagged("background-give-up", give_up));
        }
        if let Some(folder) = line.folder {
            let open = crate::focus::button(("background-folder", id), cx)
                .label(crate::i18n::text("background.open_folder"))
                .xsmall()
                .ghost()
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.reveal_path(&folder);
                });
            buttons = buttons.child(toolbar::tagged("background-open-folder", open));
        }
        let details = line.details.into_iter().map(|(text, tone)| {
            let color = match tone {
                Tone::Plain => theme.muted_foreground,
                Tone::Warning => theme.warning,
                Tone::Danger => theme.danger,
            };
            div().text_color(color).child(SharedString::from(text))
        });
        let notes = line.notes.into_iter().map(|note| {
            div()
                .debug_selector(|| "export-note".to_string())
                .text_color(theme.warning)
                .child(SharedString::from(note))
        });
        v_flex()
            .id(("background-line", id))
            .debug_selector(move || selector.clone())
            .px_3()
            .py_1p5()
            .gap_0p5()
            .when(current, |row| row.bg(theme.list_active))
            .when(place != Place::Nowhere, |row| {
                row.cursor_pointer()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(BackgroundListEvent::GoTo(place));
                    }))
            })
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(title_color)
                            .child(SharedString::from(line.title)),
                    )
                    .child(
                        div()
                            .debug_selector(move || time_selector.clone())
                            .flex_shrink_0()
                            .text_color(theme.muted_foreground)
                            .child(SharedString::from(line.time)),
                    )
                    .child(buttons),
            )
            .children(details)
            .children(notes)
    }

    fn render_header(&self, finished: bool, cx: &Context<Self>) -> Div {
        let clear = finished.then(|| {
            let button = crate::focus::button("background-clear", cx)
                .label(crate::i18n::text("background.clear"))
                .xsmall()
                .ghost()
                .on_click(cx.listener(|list, _, window, cx| {
                    list.state.update(cx, |state, cx| {
                        state.clear_tasks();
                        cx.notify();
                    });
                    list.focus_handle.focus(window, cx);
                    cx.notify();
                }));
            toolbar::tagged("background-clear", button)
        });
        h_flex()
            .flex_shrink_0()
            .px_3()
            .py_1()
            .gap_2()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .text_color(cx.theme().muted_foreground)
            .child(crate::i18n::text("background.title"))
            .children(clear)
    }
}

/// "4.2 MB of 18 MB", as far as the download got.
pub(super) fn progress_text(bytes: u64, total: u64) -> String {
    let (received, expected) = (format_bytes(bytes), format_bytes(total));
    tr!("update.progress", received = received, expected = expected)
}

fn export_tone(job: &ExportJob) -> Tone {
    match job.phase {
        ExportPhase::Failed(_) => Tone::Danger,
        _ => Tone::Plain,
    }
}

impl Render for BackgroundList {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.draws += 1;
        }
        let lines = self.lines(cx);
        let finished = lines.iter().any(|line| line.muted);
        let current = self.current(&lines).map(|(_, line)| line.id);
        let empty = lines.is_empty().then(|| {
            div()
                .debug_selector(|| "background-empty".to_string())
                .px_3()
                .py_2()
                .text_color(cx.theme().muted_foreground)
                .child(crate::i18n::text("background.empty"))
        });
        let header = self.render_header(finished, cx);
        let rows: Vec<_> = lines
            .into_iter()
            .map(|line| {
                let highlighted = Some(line.id) == current;
                self.render_line(line, highlighted, cx)
            })
            .collect();
        v_flex()
            .debug_selector(|| "background-list".to_string())
            .key_context(BACKGROUND_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|list, _: &NextTask, _, cx| list.step(true, cx)))
            .on_action(cx.listener(|list, _: &PreviousTask, _, cx| list.step(false, cx)))
            .on_action(cx.listener(Self::go))
            .on_action(cx.listener(|list, _: &CancelTask, _, cx| list.cancel_or_remove(cx)))
            .on_action(cx.listener(|list, _: &OpenTaskFolder, _, cx| list.open_folder(cx)))
            .on_action(cx.listener(|_, _: &CloseBackgroundTasks, _, cx| {
                cx.emit(BackgroundListEvent::Close);
            }))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(WIDTH))
            .max_w_full()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .text_xs()
            .shadow_md()
            .child(header)
            .child(
                v_flex()
                    .id("background-lines")
                    .max_h(px(MAX_HEIGHT))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows)
                    .children(empty),
            )
    }
}

impl Workspace {
    pub(super) fn register_background_actions<E: gpui::InteractiveElement>(
        element: E,
        cx: &mut Context<Self>,
    ) -> E {
        element.on_action(
            cx.listener(|workspace, _: &ShowBackgroundTasks, window, cx| {
                workspace.toggle_background(window, cx);
            }),
        )
    }

    /// The editor tabs a split group displays.
    fn shown_tabs(&self, cx: &App) -> HashSet<TabId> {
        let displayed: Vec<_> = self
            .center_groups(cx)
            .iter()
            .map(tab_cycle::Group::displayed_panel)
            .collect();
        self.editors
            .iter()
            .filter(|editor| displayed.contains(&tab_cycle::panel_id(editor)))
            .map(|editor| editor.read(cx).tab())
            .collect()
    }

    /// Takes what runs now into the list, and waits for what is still too young to be said.
    pub(super) fn observe_background(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let shown = self.shown_tabs(cx);
        let due = self.state.update(cx, |state, _| {
            state.observe_background(now, &shown);
            let delay = state.background_rules().delay;
            state.background.next_due(now, delay)
        });
        let scheduled = self.background.wake.as_ref().map(|(at, _)| *at);
        if due == scheduled {
            return;
        }
        self.background.wake = due.map(|due| {
            let timer = cx.background_executor().timer(due - now);
            let wake = cx.spawn(async move |workspace, cx| {
                timer.await;
                workspace
                    .update(cx, |workspace, cx| {
                        workspace.background.wake = None;
                        workspace.observe_background(cx);
                        cx.notify();
                    })
                    .ok();
            });
            (due, wake)
        });
    }

    pub fn toggle_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.background.open.is_some() {
            self.close_background(true, window, cx);
            return;
        }
        self.close_update_panel(false, window, cx);
        self.observe_background(cx);
        self.state.update(cx, |state, cx| {
            state.open_background();
            cx.notify();
        });
        let previous = window.focused(cx);
        let (state, sink) = (self.state.clone(), self.sink.clone());
        let list = cx.new(|cx| BackgroundList::new(state, sink, cx));
        list.update(cx, |list, _| list.previous_focus = previous);
        let follow = cx.subscribe_in(
            &list,
            window,
            |workspace, _, event: &BackgroundListEvent, window, cx| match event {
                BackgroundListEvent::Close => workspace.close_background(true, window, cx),
                BackgroundListEvent::GoTo(place) => workspace.go_to_task(*place, window, cx),
            },
        );
        list.focus_handle(cx).focus(window, cx);
        self.background.open = Some(OpenList {
            list,
            _follow: follow,
        });
        cx.notify();
    }

    pub(super) fn close_background(
        &mut self,
        restore_focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.background.open.take() else {
            return;
        };
        self.state.update(cx, |state, cx| {
            state.close_background();
            cx.notify();
        });
        if restore_focus {
            let previous = open.list.read(cx).previous_focus.clone();
            let previous = previous.unwrap_or_else(|| self.focus_handle.clone());
            previous.focus(window, cx);
        }
        cx.notify();
    }

    /// A dialog that comes up takes over from the list.
    pub(super) fn close_background_under_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_component::WindowExt as _;
        if window.has_active_dialog(cx) {
            self.close_background(false, window, cx);
        }
    }

    fn go_to_task(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.close_background(false, window, cx);
        match place {
            Place::Tab(tab) => {
                if let Some(panel) = self.editor_for(tab, cx) {
                    self.show_tab(tab_cycle::panel_id(&panel), window, cx);
                }
            }
            Place::Browse(browse) => {
                if let Some(panel) = self.browse_panel(browse, cx) {
                    self.show_tab(tab_cycle::panel_id(&panel), window, cx);
                }
            }
            Place::Nowhere => {}
        }
    }

    /// The word of the status bar, only while there is something to say.
    pub(super) fn render_background_text(&self, cx: &mut Context<Self>) -> Option<Div> {
        let now = cx.background_executor().now();
        let state = self.state.read(cx);
        let delay = state.background_rules().delay;
        let summary = state.background.summary(now, delay)?;
        let text = summary.text();
        let selector = format!("background-text:{text}");
        let button = crate::focus::button("background-text", cx)
            .label(SharedString::from(text))
            .tooltip(crate::i18n::text("background.title"))
            .xsmall()
            .ghost()
            .when(matches!(summary, Summary::Failed(_)), |button| {
                button.text_color(cx.theme().danger)
            })
            .on_click(cx.listener(|workspace, _, window, cx| {
                workspace.toggle_background(window, cx);
            }));
        Some(
            div()
                .debug_selector(move || selector.clone())
                .child(toolbar::tagged("background-text", button)),
        )
    }

    /// The open list, over the panels and above the status bar.
    pub(super) fn render_background_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = self.background.open.as_ref()?.list.clone();
        let bottom = look::sizes(cx).status_bar + px(4.0);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|workspace, _, window, cx| {
                        workspace.close_background(true, window, cx);
                    }),
                )
                .child(div().absolute().left(px(12.0)).bottom(bottom).child(list))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
impl Workspace {
    pub fn background_list(&self) -> Option<Entity<BackgroundList>> {
        self.background.open.as_ref().map(|open| open.list.clone())
    }
}
