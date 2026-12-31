//! Ctrl+S on a file that something else changed or deleted (docs/PROJECT.md 32.7): nothing
//! is written until the user says how. Cancel has the focus.

use std::{path::Path, rc::Rc};

use dbased_commands::FileConflict;
use gpui::{App, IntoElement as _, ParentElement as _, SharedString, Window, div};
use gpui_component::button::ButtonVariant;

use crate::question_dialog::{self, Answer, Question};

pub type Choice = Rc<dyn Fn(&mut Window, &mut App)>;

pub fn open(
    file: &Path,
    problem: FileConflict,
    overwrite: Choice,
    save_copy: Choice,
    window: &mut Window,
    cx: &mut App,
) {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let name = name.to_string();
    let (title, body) = match problem {
        FileConflict::Changed => ("query.changed_title", tr!("query.changed", file = name)),
        FileConflict::Deleted => ("query.deleted_title", tr!("query.deleted", file = name)),
    };
    let body = SharedString::from(body);
    let question = Question {
        title: crate::i18n::text(title),
        body: Rc::new(move |_| div().child(body.clone()).into_any_element()),
        other: Some(Answer {
            label: crate::i18n::text("query.save_copy"),
            variant: ButtonVariant::Secondary,
            accept: save_copy,
        }),
        answer: Some(Answer {
            label: crate::i18n::text("query.overwrite"),
            variant: ButtonVariant::Danger,
            accept: overwrite,
        }),
        dismiss: crate::i18n::text("common.cancel"),
        dismissed: Rc::new(|_| {}),
    };
    question_dialog::open(question, window, cx);
}
