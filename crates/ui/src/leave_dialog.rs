//! Commit, Roll back or Cancel, before something releases sessions with open transactions
//! (docs/PROJECT.md Part 27). One dialog lists them all. `Enter` never saves or undoes: the
//! focus starts on Cancel.

use std::{cell::Cell, time::Instant};

use dbased_commands::TransactionEnd;
use gpui::{
    App, Div, Entity, InteractiveElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};

use crate::{
    modal,
    state::{Departure, UiState},
    toolbar,
    transaction_texts::state_text,
    workspace::Workspace,
};

const DIALOG_WIDTH: f32 = 520.0;

fn title(departure: &Departure) -> &'static str {
    crate::i18n::text(match departure {
        Departure::CloseTab(_) => "transaction.leave_tab",
        Departure::Disconnect(_) => "transaction.leave_disconnect",
        Departure::Delete(_) => "confirm.delete_title",
        Departure::Save(_) => "transaction.leave_save",
        Departure::Quit => "confirm.quit_title",
    })
}

/// One line for each transaction: the tab, its connection and what waits in it.
fn rows(state: &UiState, departure: &Departure, now: Instant) -> Vec<String> {
    let tabs = state.tabs_at_stake(departure);
    let lines = tabs.into_iter().filter_map(|tab| {
        let model = state.tabs.get(tab)?;
        let waiting = match model.transaction {
            Some(open) => {
                let mut info = open.info;
                info.aborted = model.is_aborted();
                state_text(&info, open.minutes(now))
            }
            None => crate::i18n::text("tab.in_transaction").to_string(),
        };
        let connection = state.connections.name(model.connection);
        Some(tr!(
            "transaction.leave_row",
            tab = model.title,
            connection = connection,
            state = waiting
        ))
    });
    lines.collect()
}

fn note(text: impl Into<SharedString>) -> Div {
    div().text_sm().child(text.into())
}

fn body(state: &UiState, departure: &Departure, notes: &str, cx: &App) -> Div {
    let now = cx.background_executor().now();
    let waiting = state.leaving.as_ref();
    let blocked = state.commit_blocked(&state.tabs_at_stake(departure));
    v_flex()
        .debug_selector(|| "leave-dialog".to_string())
        .gap_2()
        .children((!notes.is_empty()).then(|| note(notes.to_string())))
        .children(rows(state, departure, now).into_iter().map(|line| {
            note(line)
                .debug_selector(|| "leave-row".to_string())
                .px_2()
                .border_l_2()
                .border_color(cx.theme().warning)
        }))
        .children(match waiting {
            Some(leaving) => Some(note(crate::i18n::text(match leaving.end {
                TransactionEnd::Commit => "transaction.committing",
                TransactionEnd::Rollback => "transaction.rolling_back",
            }))),
            None => blocked
                .map(|key| note(crate::i18n::text(key)).text_color(cx.theme().muted_foreground)),
        })
}

/// `notes` says what else would be lost.
pub fn open(
    workspace: Entity<Workspace>,
    state: Entity<UiState>,
    departure: Departure,
    notes: String,
    window: &mut Window,
    cx: &mut App,
) {
    let cancel_focus = cx.focus_handle();
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            // @NOTE: deferred, or the dialog takes the focus back after its first build.
            let cancel_focus = cancel_focus.clone();
            window.defer(cx, move |window, cx| cancel_focus.focus(window, cx));
        }
        let current = state.read(cx);
        let waiting = current.leaving.is_some();
        let tabs = current.tabs_at_stake(&departure);
        let commit_offered = current.commit_blocked(&tabs).is_none();
        let content = body(current, &departure, &notes, cx);
        let choose = |end: TransactionEnd| {
            let (workspace, departure) = (workspace.clone(), departure.clone());
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                workspace.update(cx, |workspace, cx| {
                    workspace.leave_chosen(departure.clone(), end, window, cx);
                });
            }
        };
        let cancel_workspace = workspace.clone();
        let cancel = Button::new("leave-cancel")
            .label(crate::i18n::text("common.cancel"))
            .outline()
            .small()
            .track_focus(&cancel_focus)
            .on_click(move |_, window, cx| {
                cancel_workspace.update(cx, |workspace, cx| {
                    if workspace.cancel_leave(cx) {
                        workspace.leave_dismissed();
                        window.close_dialog(cx);
                    }
                });
            });
        let cancel = modal::show_focus(cancel, &cancel_focus, window, cx);
        let rollback = Button::new("leave-rollback")
            .label(crate::i18n::text("transaction.rollback"))
            .danger()
            .small()
            .disabled(waiting)
            .on_click(choose(TransactionEnd::Rollback));
        let commit = commit_offered.then(|| {
            let button = Button::new("leave-commit")
                .label(crate::i18n::text("transaction.commit"))
                .primary()
                .small()
                .disabled(waiting)
                .on_click(choose(TransactionEnd::Commit));
            toolbar::tagged("leave-commit", button)
        });
        let on_enter = cancel_focus.clone();
        let (escaping, closed) = (workspace.clone(), workspace.clone());
        shell
            .title(title(&departure))
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
            .on_ok(move |_, window, _| !waiting && on_enter.is_focused(window))
            // @NOTE: while ending, Esc cancels that and the dialog waits for the answer.
            .on_cancel(move |_, _, cx| {
                escaping.update(cx, |workspace, cx| workspace.cancel_leave(cx))
            })
            .on_close(move |_, _, cx| {
                closed.update(cx, |workspace, _| workspace.leave_dismissed());
            })
            .child(content)
            .footer(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(toolbar::tagged("leave-cancel", cancel))
                    .child(toolbar::tagged("leave-rollback", rollback))
                    .children(commit),
            )
    });
}
