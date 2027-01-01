//! What the user must see about a transaction, and the question before MySQL saves what waits
//! (docs/PROJECT.md Part 27).

use std::cell::Cell;

use dbased_commands::{ErrorKind, TransactionEnd};
use gpui::{
    App, Div, Entity, InteractiveElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _, button::ButtonVariants as _, h_flex, v_flex,
};

use crate::{
    modal,
    state::{ImplicitQuestion, TransactionNotice, UiState},
    toolbar,
    workspace::Workspace,
};

const DIALOG_WIDTH: f32 = 520.0;

/// The title of a notice and its lines.
fn words(notice: &TransactionNotice) -> (String, Vec<String>) {
    match notice {
        TransactionNotice::ChangesLost { tab, statements } => {
            let tab = tab.clone().unwrap_or_else(|| tr!("transaction.closed_tab"));
            let line = match statements {
                0 => tr!("transaction.lost_none", tab = tab),
                count => tr_count!("transaction.lost", *count, tab = tab),
            };
            (tr!("transaction.lost_title"), vec![line])
        }
        TransactionNotice::EndFailed {
            tab,
            end,
            error,
            still_open,
        } => {
            let unknown = error.kind == ErrorKind::CommitUnknown;
            let title = match end {
                _ if unknown => tr!("transaction.unknown_title"),
                TransactionEnd::Commit => tr!("transaction.commit_failed"),
                TransactionEnd::Rollback => tr!("transaction.rollback_failed"),
            };
            let mut lines = vec![format!("{tab}: {}", crate::i18n::error_message(error))];
            if unknown {
                lines.push(tr!("transaction.unknown_check"));
            } else if *still_open {
                lines.push(tr!("transaction.still_open"));
            }
            (title, lines)
        }
    }
}

fn body(state: &UiState) -> (String, Div) {
    let notices: Vec<_> = state.transaction_notices.iter().map(words).collect();
    let title = match notices.as_slice() {
        [(title, _)] => title.clone(),
        _ => tr!("transaction.notices_title"),
    };
    let lines = notices.into_iter().flat_map(|(_, lines)| lines);
    let content = v_flex()
        .debug_selector(|| "transaction-notice".to_string())
        .gap_2()
        .children(lines.map(|line| div().text_sm().child(SharedString::from(line))));
    (title, content)
}

/// Stays until the user closes it; new notices join it.
pub fn open_notices(
    workspace: Entity<Workspace>,
    state: Entity<UiState>,
    window: &mut Window,
    cx: &mut App,
) {
    // @NOTE: opens by itself, maybe while the user types: the button has no focus, or that Enter
    // would dismiss the news of lost work unread. The text takes the focus, or the library
    // would give it to a button.
    let body_focus = cx.focus_handle();
    let first_build = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        modal::focus_on_open(&first_build, &body_focus, window, cx);
        let (title, content) = body(state.read(cx));
        let seen = workspace.clone();
        let ok = crate::focus::button("notice-ok", cx)
            .label(crate::i18n::text("common.ok"))
            .primary()
            .small()
            .on_click({
                let workspace = workspace.clone();
                move |_, window, cx| {
                    workspace.update(cx, |workspace, cx| workspace.notices_seen(cx));
                    window.close_dialog(cx);
                }
            });
        shell
            .title(SharedString::from(title))
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
            .on_close(move |_, _, cx| {
                seen.update(cx, |workspace, cx| workspace.notices_seen(cx));
            })
            .child(div().track_focus(&body_focus).child(content))
            .footer(
                h_flex()
                    .justify_end()
                    .child(toolbar::tagged("notice-ok", ok)),
            )
    });
}

/// Asks before running what would save the waiting statements; Cancel has the focus.
pub fn open_implicit(
    workspace: Entity<Workspace>,
    question: ImplicitQuestion,
    window: &mut Window,
    cx: &mut App,
) {
    let cancel_focus = cx.focus_handle();
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        modal::focus_on_open(&initial_focus, &cancel_focus, window, cx);
        let cancel = crate::focus::button("implicit-cancel", cx)
            .label(crate::i18n::text("common.cancel"))
            .outline()
            .small()
            .track_focus(&cancel_focus)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let cancel = crate::focus::marked(cancel, &cancel_focus, window, cx);
        let (running, asked) = (workspace.clone(), question.clone());
        let run = crate::focus::button("implicit-run", cx)
            .label(crate::i18n::text("transaction.run_and_save"))
            .danger()
            .small()
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                running.update(cx, |workspace, cx| {
                    workspace.run_allowing_commit(asked.clone(), cx);
                });
            });
        let line = tr_count!("transaction.also_saves", question.statements);
        shell
            .title(crate::i18n::text("transaction.implicit_title"))
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
            .child(
                div()
                    .debug_selector(|| "implicit-commit".to_string())
                    .text_sm()
                    .text_color(cx.theme().foreground)
                    .child(SharedString::from(line)),
            )
            .footer(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(toolbar::tagged("implicit-cancel", cancel))
                    .child(modal::no_enter(toolbar::tagged("implicit-run", run))),
            )
    });
}
