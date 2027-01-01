//! The name of a query tab and of its file (docs/PROJECT.md 32.7). The dialog stays open
//! until the file is renamed, and says why when the Core refuses the name.

use std::cell::Cell;

use dbased_commands::{Command, TabId};
use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::ButtonVariants as _,
    h_flex,
    input::{Input, InputState, SelectAll},
    v_flex,
};

use crate::{
    client::{self, CommandSink},
    modal,
    state::{RenameWatch, UiState},
    toolbar,
};

const DIALOG_WIDTH: f32 = 360.0;

pub struct RenameQueryDialog {
    state: Entity<UiState>,
    sink: CommandSink,
    tab: TabId,
    name: Entity<InputState>,
    error: Option<SharedString>,
    /// Closes the dialog when the Core says the file was renamed.
    _answers: Option<Subscription>,
}

pub fn open(
    state: Entity<UiState>,
    sink: CommandSink,
    tab: TabId,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(current) = state.read(cx).tabs.get(tab).map(|tab| tab.title.clone()) else {
        return;
    };
    let dialog = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx));
        name.update(cx, |input, cx| input.set_value(current, window, cx));
        RenameQueryDialog {
            state,
            sink,
            tab,
            name,
            error: None,
            _answers: None,
        }
    });
    dialog.update(cx, |dialog, cx| {
        let answers = cx.observe_in(&dialog.state, window, RenameQueryDialog::follow_answer);
        dialog._answers = Some(answers);
    });
    let initial_focus = Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        if initial_focus.replace(false) {
            let content = dialog.clone();
            window.defer(cx, move |window, cx| {
                content.update(cx, |dialog, cx| dialog.focus_name(window, cx));
            });
        }
        let on_ok = dialog.clone();
        let on_close = dialog.clone();
        shell
            .title(crate::i18n::text("query.rename_title"))
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
            .on_ok(move |_, _, cx| on_ok.update(cx, |dialog, cx| dialog.submit(cx)))
            .on_close(move |_, _, cx| {
                on_close.update(cx, |dialog, cx| dialog.stop_waiting(cx));
            })
            .child(dialog.clone())
    });
}

impl RenameQueryDialog {
    /// Focuses the name with all of it selected, so typing replaces it.
    fn focus_name(&self, window: &mut Window, cx: &mut App) {
        self.name.update(cx, |input, cx| input.focus(window, cx));
        window.dispatch_action(Box::new(SelectAll), cx);
    }

    /// Whether the dialog is done with.
    fn submit(&mut self, cx: &mut Context<Self>) -> bool {
        let name = self.name.read(cx).value().trim().to_string();
        let state = self.state.read(cx);
        let refusal = match () {
            () if state.rename_watch.is_some() => return false,
            () if name.is_empty() => Some("query.name_required"),
            () if state.is_writing_query(self.tab) => Some("query.still_saving"),
            () => None,
        };
        self.error = refusal.map(|key| SharedString::from(crate::i18n::text(key)));
        cx.notify();
        if self.error.is_some() {
            return false;
        }
        let tab = self.tab;
        let unchanged = self.state.read(cx).tabs.get(tab);
        if unchanged.is_some_and(|model| model.title == name) {
            return true;
        }
        let command = self.state.update(cx, |state, cx| {
            cx.notify();
            let command = state.rename_query(tab, name);
            state.rename_watch = command.as_ref().and_then(watch_of);
            command
        });
        // @NOTE: a tab without a file is renamed here and now.
        let done = command.is_none();
        let commands = command.into_iter().collect();
        client::dispatch(&self.sink, &self.state, commands, cx);
        done
    }

    fn follow_answer(
        &mut self,
        state: Entity<UiState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let watch = state.read(cx).rename_watch.as_ref();
        let Some(outcome) = watch.and_then(|watch| watch.outcome.clone()) else {
            return;
        };
        state.update(cx, |state, _| state.rename_watch = None);
        match outcome {
            Ok(()) => window.close_dialog(cx),
            Err(message) => {
                self.error = Some(message.into());
                cx.notify();
            }
        }
    }

    /// Whatever the Core answers after the dialog is gone goes to the status bar.
    fn stop_waiting(&mut self, cx: &mut Context<Self>) {
        self._answers = None;
        self.state.update(cx, |state, _| state.rename_watch = None);
    }
}

fn watch_of(command: &Command) -> Option<RenameWatch> {
    let Command::RenameQueryFile { request, .. } = command else {
        return None;
    };
    Some(RenameWatch {
        request: *request,
        outcome: None,
    })
}

impl Render for RenameQueryDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let error = self.error.clone().map(|message| {
            div()
                .debug_selector(|| "rename-query-error".to_string())
                .text_sm()
                .text_color(cx.theme().danger)
                .child(message)
        });
        let save = crate::focus::button("save-query-name", cx)
            .label(crate::i18n::text("common.save"))
            .primary()
            .small()
            .on_click(cx.listener(|dialog, _, window, cx| {
                if dialog.submit(cx) {
                    window.close_dialog(cx);
                }
            }));
        let cancel = crate::focus::button("close-query-name", cx)
            .label(crate::i18n::text("common.cancel"))
            .outline()
            .small()
            .on_click(|_, window, cx| window.close_dialog(cx));
        modal::answer_from_fields(v_flex())
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_sm().child(crate::i18n::text("query.name")))
                    .child(Input::new(&self.name)),
            )
            .children(error)
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(cancel)
                    .child(toolbar::tagged("save-query-name", save)),
            )
    }
}
