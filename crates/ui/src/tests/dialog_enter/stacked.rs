//! One Enter answers one dialog. A button is clicked when the key is released, by which time
//! another dialog may be up.

use std::{cell::Cell, rc::Rc};

use gpui::{InteractiveElement as _, ParentElement as _, Styled as _, Window, div, px};

use super::*;
use crate::modal;

/// Opens a question that counts its yes in `agreed`.
fn ask(agreed: &Rc<Cell<usize>>, window: &mut Window, cx: &mut gpui::App) {
    let agreed = agreed.clone();
    modal::question("Agree", window, cx, move |alert, _, _| {
        let agreed = agreed.clone();
        alert.title("Question").on_ok(move |_, _, _| {
            agreed.set(agreed.get() + 1);
            true
        })
    });
}

#[gpui::test]
fn one_enter_answers_only_the_top_question(cx: &mut TestAppContext) {
    let (_workspace, _sent, cx) = launch_on(FakeCore::new(), cx);
    let (below, above) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    cx.update(|window, cx| ask(&below, window, cx));
    settle(cx);
    cx.update(|window, cx| ask(&above, window, cx));
    settle(cx);

    tab_to("ok", cx);
    press_key("enter", cx);

    assert_eq!((above.get(), below.get()), (1, 0));
    assert!(dialog_open(cx));
}

#[gpui::test]
fn the_release_of_enter_does_not_answer_a_question_it_opened(cx: &mut TestAppContext) {
    let (_workspace, _sent, cx) = launch_on(FakeCore::new(), cx);
    let agreed = Rc::new(Cell::new(0));
    let focus = cx.update(|_, cx| cx.focus_handle());
    // A list that answers with Enter, as the folder picker does: it acts as the key goes down.
    cx.update(|window, cx| {
        let (agreed, list) = (agreed.clone(), focus.clone());
        modal::open(window, cx, move |shell, _, _| {
            let agreed = agreed.clone();
            let body = div()
                .key_context(modal::ANSWERS_CONTEXT)
                .track_focus(&list)
                .child(div().size(px(20.0)));
            shell.child(body).on_ok(move |_, window, cx| {
                ask(&agreed, window, cx);
                false
            })
        });
    });
    settle(cx);
    cx.update(|window, cx| focus.focus(window, cx));
    settle(cx);

    press_key("enter", cx);

    assert_eq!(agreed.get(), 0);
    assert!(
        has_focus("cancel", cx),
        "the new question is still up, on Cancel"
    );
}

#[gpui::test]
fn enter_on_the_text_of_a_dialog_answers_nothing(cx: &mut TestAppContext) {
    let (_workspace, _sent, cx) = launch_on(FakeCore::new(), cx);
    let agreed = Rc::new(Cell::new(0));
    let text = cx.update(|_, cx| cx.focus_handle());
    cx.update(|window, cx| {
        let (agreed, text) = (agreed.clone(), text.clone());
        modal::open(window, cx, move |shell, _, _| {
            let agreed = agreed.clone();
            let body = div().track_focus(&text).child(div().size(px(20.0)));
            shell.child(body).on_ok(move |_, _, _| {
                agreed.set(agreed.get() + 1);
                true
            })
        });
    });
    settle(cx);
    // Where a click on the dialog's text leaves the focus: nothing there takes the key.
    cx.update(|window, cx| text.focus(window, cx));
    settle(cx);

    press_key("enter", cx);

    assert_eq!((agreed.get(), dialog_open(cx)), (0, true));
}
