//! The question before a possible write (docs/PROJECT.md 16.4). `Enter` never runs: the focus
//! starts on Cancel, and running takes a click, or `Tab` to the button and `Space`. `Enter` on
//! the focused Cancel closes.

use std::cell::Cell;

use gpui::{
    App, Div, Entity, InteractiveElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};

use crate::{
    environment, modal,
    state::{UiState, WriteQuestion, WriteStatement, format_count},
    toolbar,
};

const DIALOG_WIDTH: f32 = 620.0;
/// Past these the dialog says how much more there is instead of drawing it.
const MAX_STATEMENT_CHARS: usize = 10_000;
const MAX_STATEMENTS: usize = 100;

/// A statement's text in the editor font, whole up to a limit that it names.
fn statement_text(text: &str, cx: &App) -> Div {
    let shown: String = text.chars().take(MAX_STATEMENT_CHARS).collect();
    let hidden = text[shown.len()..].chars().count();
    let more = (hidden > 0).then(|| {
        let count = format_count(hidden as u64);
        div()
            .text_color(cx.theme().warning)
            .child(SharedString::from(tr!(
                "confirm_write.more_characters",
                count = count
            )))
    });
    v_flex()
        .debug_selector(|| "statement-text".to_string())
        .p_2()
        .gap_1()
        .border_1()
        .border_color(cx.theme().border)
        .rounded_sm()
        .text_xs()
        .text_color(cx.theme().foreground)
        .font_family(cx.theme().mono_font_family.clone())
        .child(SharedString::from(shown))
        .children(more)
}

fn title(state: &UiState, question: &WriteQuestion) -> SharedString {
    let connection = state.connections.get(question.connection);
    let name = match connection.and_then(|known| known.settings.environment.as_ref()) {
        Some(environment) => environment::name(environment).to_string(),
        None => state.connections.name(question.connection),
    };
    tr!("confirm_write.title", name = name).into()
}

fn statement(written: &WriteStatement, numbered: bool, cx: &App) -> Div {
    let line = numbered.then(|| {
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(SharedString::from(tr!(
                "confirm_write.line",
                line = written.line
            )))
    });
    v_flex()
        .gap_1()
        .children(line)
        .child(statement_text(&written.text, cx))
}

fn body(state: &Entity<UiState>, question: &WriteQuestion, cx: &App) -> Div {
    let heading = state
        .read(cx)
        .connections
        .get(question.connection)
        .map(|connection| environment::connection_heading(connection, cx));
    let several = question.total > 1;
    let summary = several.then(|| {
        let total = format_count(question.total as u64);
        let text = tr_count!(
            "confirm_write.summary",
            question.writes.len(),
            total = total
        );
        div().text_sm().child(SharedString::from(text))
    });
    let hidden = question.writes.len().saturating_sub(MAX_STATEMENTS);
    let more = (hidden > 0).then(|| {
        div()
            .text_sm()
            .text_color(cx.theme().warning)
            .child(SharedString::from(tr!(
                "confirm_write.more_statements",
                count = format_count(hidden as u64)
            )))
    });
    v_flex()
        .debug_selector(|| "confirm-write".to_string())
        .gap_3()
        .children(heading)
        .children(summary)
        .children(
            question
                .writes
                .iter()
                .take(MAX_STATEMENTS)
                .map(|written| statement(written, several, cx)),
        )
        .children(more)
        .children(question.also_saves.map(|statements| {
            let line = tr_count!("transaction.also_saves", statements);
            div()
                .debug_selector(|| "also-saves".to_string())
                .text_sm()
                .text_color(cx.theme().warning)
                .child(SharedString::from(line))
        }))
}

/// Asks about `question`; `on_run` runs only when the user picks the Run button.
pub fn open(
    state: Entity<UiState>,
    question: WriteQuestion,
    on_run: impl Fn(&mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title(state.read(cx), &question);
    let run_label: SharedString = match question.total {
        1 => crate::i18n::text("confirm_write.run").into(),
        total => tr!("confirm_write.run_all", count = format_count(total as u64)).into(),
    };
    let cancel_focus = cx.focus_handle();
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            // @NOTE: deferred, or the dialog takes the focus back after its first build.
            let cancel_focus = cancel_focus.clone();
            window.defer(cx, move |window, cx| cancel_focus.focus(window, cx));
        }
        let on_run = on_run.clone();
        let on_enter = cancel_focus.clone();
        let cancel = Button::new("write-cancel")
            .label(crate::i18n::text("common.cancel"))
            .outline()
            .small()
            .track_focus(&cancel_focus)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let cancel = modal::show_focus(cancel, &cancel_focus, window, cx);
        let run = Button::new("write-run")
            .label(run_label.clone())
            .danger()
            .small()
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                on_run(window, cx);
            });
        shell
            .title(title.clone())
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
            // @NOTE: the dialog takes Enter before the focused button sees it. It answers
            // for Cancel only, so no Enter ever runs.
            .on_ok(move |_, window, _| on_enter.is_focused(window))
            .child(body(&state, &question, cx))
            .footer(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(toolbar::tagged("write-cancel", cancel))
                    .child(toolbar::tagged("write-run", run)),
            )
    });
}
