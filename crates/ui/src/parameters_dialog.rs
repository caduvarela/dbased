//! The values of a run's `:name` parameters (docs/PROJECT.md 29.3). On a connection that
//! confirms writes it is also that question, and `Enter` never runs.

use std::{cell::Cell, rc::Rc};

use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};

use crate::{
    client::{self, CommandSink},
    confirm_write, modal,
    state::{ParameterPrompt, UiState, format_count},
    toolbar,
};

mod row;

use row::Row;

const DIALOG_WIDTH: f32 = 540.0;
const CONFIRM_WIDTH: f32 = 620.0;
const ROWS_HEIGHT: f32 = 320.0;

pub struct ParametersDialog {
    state: Entity<UiState>,
    sink: CommandSink,
    prompt: Rc<ParameterPrompt>,
    rows: Vec<Row>,
    written_focus: FocusHandle,
    cancel_focus: FocusHandle,
    run_focus: FocusHandle,
}

/// Where the keyboard goes when the dialog opens.
enum First {
    Field(usize),
    Cancel,
}

pub fn open(
    state: Entity<UiState>,
    sink: CommandSink,
    prompt: ParameterPrompt,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ParametersDialog> {
    let confirm = prompt.confirm.clone();
    let title: SharedString = match &confirm {
        Some(question) => confirm_write::title(state.read(cx), question),
        None => crate::i18n::text("parameters.title").into(),
    };
    let width = if confirm.is_some() {
        CONFIRM_WIDTH
    } else {
        DIALOG_WIDTH
    };
    let dialog = cx.new(|cx| ParametersDialog::new(state, sink, prompt, window, cx));
    let content = dialog.clone();
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            let content = content.clone();
            // @NOTE: deferred, or the dialog takes the focus back after its first build.
            window.defer(cx, move |window, cx| {
                content.update(cx, |dialog, cx| dialog.focus_first(window, cx));
            });
        }
        let entered = content.clone();
        shell
            .title(title.clone())
            .w(px(width))
            .overlay_closable(false)
            .on_ok(move |_, window, cx| entered.update(cx, |dialog, cx| dialog.enter(window, cx)))
            .child(content.clone())
    });
    dialog
}

impl ParametersDialog {
    fn new(
        state: Entity<UiState>,
        sink: CommandSink,
        prompt: ParameterPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let rows = prompt
            .rows
            .iter()
            .enumerate()
            .map(|(index, asked)| Row::new(index, asked, window, cx))
            .collect();
        Self {
            state,
            sink,
            prompt: Rc::new(prompt),
            rows,
            written_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            run_focus: cx.focus_handle().tab_stop(true),
        }
    }

    fn confirms(&self) -> bool {
        self.prompt.confirm.is_some()
    }

    /// The first empty field, or the one asked for. On a connection that confirms writes,
    /// Cancel when nothing is empty.
    fn first(&self, cx: &App) -> First {
        let wanted = self.prompt.focus.as_ref();
        let wanted = wanted.and_then(|name| self.rows.iter().position(|row| &row.name == name));
        if let Some(index) = wanted {
            return First::Field(index);
        }
        let empty = self.rows.iter().position(|row| !row.is_filled(cx));
        match empty {
            Some(index) => First::Field(index),
            None if self.confirms() => First::Cancel,
            None => First::Field(0),
        }
    }

    fn focus_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.first(cx) {
            First::Field(index) => self.focus_row(index, window, cx),
            First::Cancel => self.cancel_focus.focus(window, cx),
        }
    }

    fn focus_row(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.get(index) {
            row.focus(window, cx);
        }
    }

    /// What `Enter` does where the keyboard is; whether the dialog closes.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.cancel_focus.is_focused(window) {
            return true;
        }
        if self.written_focus.is_focused(window) {
            return !self.confirms() && self.run_as_written(cx);
        }
        let field = self.rows.iter().position(|row| row.is_focused(window, cx));
        if let Some(current) = field {
            let after = (1..self.rows.len()).map(|step| (current + step) % self.rows.len());
            let next = after
                .into_iter()
                .find(|index| !self.rows[*index].is_filled(cx));
            if let Some(next) = next {
                self.focus_row(next, window, cx);
                return false;
            }
        }
        !self.confirms() && self.run(window, cx)
    }

    /// Runs with what the fields hold, unless one is still empty.
    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut first_empty = None;
        for (index, row) in self.rows.iter_mut().enumerate() {
            if !row.is_filled(cx) {
                row.offer_empty();
                first_empty.get_or_insert(index);
            }
        }
        if let Some(index) = first_empty {
            self.focus_row(index, window, cx);
            cx.notify();
            return false;
        }
        let values = self.rows.iter().map(|row| row.parameter(cx)).collect();
        let prompt = (*self.prompt).clone();
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.run_with_values(prompt, values)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
        true
    }

    fn run_as_written(&mut self, cx: &mut Context<Self>) -> bool {
        let prompt = (*self.prompt).clone();
        let commands = self.state.update(cx, |state, cx| {
            cx.notify();
            state.run_as_written(prompt)
        });
        client::dispatch(&self.sink, &self.state, commands, cx);
        true
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let run_label: SharedString = match &self.prompt.confirm {
            Some(question) if question.total > 1 => {
                let count = format_count(question.total as u64);
                tr!("confirm_write.run_all", count = count).into()
            }
            Some(_) => crate::i18n::text("confirm_write.run").into(),
            None => crate::i18n::text("parameters.run").into(),
        };
        let written = Button::new("parameters-written")
            .label(crate::i18n::text("parameters.run_as_written"))
            .ghost()
            .small()
            .track_focus(&self.written_focus)
            .on_click(cx.listener(|dialog, _, window, cx| {
                if dialog.run_as_written(cx) {
                    window.close_dialog(cx);
                }
            }));
        let cancel = Button::new("parameters-cancel")
            .label(crate::i18n::text("common.cancel"))
            .outline()
            .small()
            .track_focus(&self.cancel_focus)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let run = Button::new("parameters-run")
            .label(run_label)
            .small()
            .track_focus(&self.run_focus)
            .on_click(cx.listener(|dialog, _, window, cx| {
                if dialog.run(window, cx) {
                    window.close_dialog(cx);
                }
            }));
        let run = if self.confirms() {
            run.danger()
        } else {
            run.primary()
        };
        h_flex()
            .gap_2()
            .flex_wrap()
            .child(toolbar::tagged("parameters-written", written))
            .child(div().flex_1())
            .child(toolbar::tagged("parameters-cancel", cancel))
            .child(toolbar::tagged("parameters-run", run))
    }

    #[cfg(test)]
    pub fn field_text(&self, index: usize, cx: &App) -> String {
        self.rows[index].text(cx)
    }

    #[cfg(test)]
    pub fn focused_row(&self, window: &Window, cx: &App) -> Option<usize> {
        self.rows.iter().position(|row| row.is_focused(window, cx))
    }

    #[cfg(feature = "scenarios")]
    pub fn set_field_text(
        &mut self,
        index: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rows[index].set_text(text, window, cx);
    }
}

impl Render for ParametersDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let question = self.prompt.confirm.as_ref().map(|question| {
            confirm_write::body(&self.state, question, cx)
                .border_t_1()
                .border_color(cx.theme().border)
                .pt_3()
        });
        let rows: Vec<_> = (0..self.rows.len())
            .map(|index| self.rows[index].render(index, cx))
            .collect();
        v_flex()
            .debug_selector(|| "parameters".to_string())
            .gap_3()
            .child(
                v_flex()
                    .id("parameter-rows")
                    .max_h(px(ROWS_HEIGHT))
                    .overflow_y_scroll()
                    .gap_2()
                    .children(rows),
            )
            .children(question)
            .child(self.footer(cx))
    }
}
