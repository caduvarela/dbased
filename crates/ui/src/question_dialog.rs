//! A question about security: trusting a server, or giving a protection up. Cancel has the
//! focus, so a stray Enter accepts nothing (docs/PROJECT.md 28.4).

use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window, div, px,
};
use gpui_component::{
    WindowExt as _,
    button::{ButtonVariant, ButtonVariants as _},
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
    /// A second way to accept, shown between the dismissal and `answer`.
    pub other: Option<Answer>,
    /// The label of the focused button, which changes nothing.
    pub dismiss: &'static str,
    /// Also run when the dialog is dismissed with Escape.
    pub dismissed: Rc<dyn Fn(&mut App)>,
}

pub struct QuestionDialog {
    question: Question,
    dismiss_focus: FocusHandle,
}

pub fn open(question: Question, window: &mut Window, cx: &mut App) {
    let title = question.title;
    let dismissed = question.dismissed.clone();
    let dialog = cx.new(|cx| QuestionDialog {
        question,
        dismiss_focus: cx.focus_handle().tab_stop(true),
    });
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        let focus = dialog.read(cx).dismiss_focus.clone();
        modal::focus_on_open(&initial_focus, &focus, window, cx);
        let dismissed = dismissed.clone();
        shell
            .title(title)
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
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

    fn accept(&mut self, answer: &Answer, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        (answer.accept)(window, cx);
    }

    fn accept_button(&self, id: &'static str, answer: &Answer, cx: &mut Context<Self>) -> Div {
        let chosen = answer.clone();
        let button = crate::focus::button(id, cx)
            .label(SharedString::from(answer.label))
            .with_variant(answer.variant)
            .on_click(cx.listener(move |dialog, event: &ClickEvent, window, cx| {
                // @NOTE: the second click of a double click must not answer the next
                // question.
                if event.click_count() <= 1 {
                    dialog.accept(&chosen, window, cx);
                }
            }));
        div().debug_selector(|| id.to_string()).child(button)
    }
}

impl Render for QuestionDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = (self.question.body)(cx);
        let dismiss = crate::focus::button("dismiss-question", cx)
            .label(SharedString::from(self.question.dismiss))
            .outline()
            .track_focus(&self.dismiss_focus)
            .on_click(cx.listener(|dialog, _, window, cx| dialog.dismiss(window, cx)));
        let dismiss = crate::focus::marked(dismiss, &self.dismiss_focus, window, cx);
        let answers = [
            ("other-question", self.question.other.clone()),
            ("accept-question", self.question.answer.clone()),
        ];
        let answers: Vec<Div> = answers
            .into_iter()
            .filter_map(|(id, answer)| Some(self.accept_button(id, &answer?, cx)))
            .collect();
        v_flex().gap_3().child(body).child(
            h_flex()
                .justify_end()
                .gap_2()
                .child(
                    div()
                        .debug_selector(|| "dismiss-question".to_string())
                        .child(dismiss),
                )
                .children(answers),
        )
    }
}
