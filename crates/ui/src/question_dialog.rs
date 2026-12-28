//! A question about security: trusting a server, or giving a protection up. Cancel has the
//! focus, so a stray Enter accepts nothing (docs/PROJECT.md 28.4).

use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window, div, px,
};
use gpui_component::{
    WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    h_flex, v_flex,
};

use crate::modal;

const DIALOG_WIDTH: f32 = 440.0;

type Body = Rc<dyn Fn(&mut App) -> AnyElement>;
type Accept = Rc<dyn Fn(&mut Window, &mut App)>;

/// What accepting does, and how its button looks.
#[derive(Clone)]
pub struct Answer {
    pub label: &'static str,
    pub variant: ButtonVariant,
    pub accept: Accept,
}

#[derive(Clone)]
pub struct Question {
    pub title: &'static str,
    pub body: Body,
    /// `None` when there is nothing to accept, only something to read.
    pub answer: Option<Answer>,
    /// The label of the focused button, which changes nothing.
    pub dismiss: &'static str,
    /// Also run when the dialog is dismissed with Escape.
    pub dismissed: Rc<dyn Fn(&mut App)>,
}

pub struct QuestionDialog {
    question: Question,
    dismiss_focus: FocusHandle,
    accept_focus: FocusHandle,
}

pub fn open(question: Question, window: &mut Window, cx: &mut App) {
    let title = question.title;
    let dismissed = question.dismissed.clone();
    let dialog = cx.new(|cx| QuestionDialog {
        question,
        dismiss_focus: cx.focus_handle().tab_stop(true),
        accept_focus: cx.focus_handle().tab_stop(true),
    });
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            let focus = dialog.read(cx).dismiss_focus.clone();
            // @NOTE: opening a dialog focuses it after this runs, so the button waits for that.
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        let dismissed = dismissed.clone();
        let entered = dialog.clone();
        shell
            .title(title)
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
            // @NOTE: the dialog takes Enter before its buttons do, so it is passed on to the
            // focused one. It closes itself there, so this never does.
            .on_ok(move |_, window, cx| {
                entered.update(cx, |dialog, cx| dialog.enter(window, cx));
                false
            })
            .on_cancel(move |_, _, cx| {
                dismissed(cx);
                true
            })
            .child(dialog.clone())
    });
}

impl QuestionDialog {
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.question.dismissed)(cx);
        window.close_dialog(cx);
    }

    /// Enter accepts only once the focus was moved to the accepting button.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.accept_focus.is_focused(window) {
            self.accept(window, cx);
        } else {
            self.dismiss(window, cx);
        }
    }

    fn accept_clicked(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        // @NOTE: the second click of a double click must not answer the next question.
        if event.click_count() <= 1 {
            self.accept(window, cx);
        }
    }

    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(answer) = self.question.answer.clone() else {
            return;
        };
        window.close_dialog(cx);
        (answer.accept)(window, cx);
    }
}

impl Render for QuestionDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = (self.question.body)(cx);
        let dismiss = Button::new("dismiss-question")
            .label(SharedString::from(self.question.dismiss))
            .outline()
            .track_focus(&self.dismiss_focus)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.dismiss(window, cx)));
        let dismiss = modal::show_focus(dismiss, &self.dismiss_focus, window, cx);
        let accept = self.question.answer.as_ref().map(|answer| {
            div()
                .debug_selector(|| "accept-question".to_string())
                .child(modal::show_focus(
                    Button::new("accept-question")
                        .label(SharedString::from(answer.label))
                        .with_variant(answer.variant)
                        .track_focus(&self.accept_focus)
                        .on_click(cx.listener(Self::accept_clicked)),
                    &self.accept_focus,
                    window,
                    cx,
                ))
        });
        v_flex().gap_3().child(body).child(
            h_flex()
                .justify_end()
                .gap_2()
                .child(
                    div()
                        .debug_selector(|| "dismiss-question".to_string())
                        .child(dismiss),
                )
                .children(accept),
        )
    }
}
