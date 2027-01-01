//! The dialogs that take connections to another machine (docs/PROJECT.md 33.3).

mod export;
mod import;

use gpui::{
    App, Context, Div, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, SharedString, Stateful, Styled as _, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
};

use crate::{modal, toolbar};

pub use export::open_export;
#[cfg(feature = "scenarios")]
pub use import::open_import;
pub use import::start_import;

pub const FILE_NAME: &str = "dbased-connections.toml";
const DIALOG_WIDTH: f32 = 560.0;
/// What a dialog takes besides its list, so its buttons stay on screen.
const HEIGHT_AROUND_LIST: f32 = 360.0;
const MIN_LIST_HEIGHT: f32 = 160.0;
const MAX_LIST_HEIGHT: f32 = 420.0;

fn list_height(window: &Window) -> Pixels {
    let spare = window.viewport_size().height - px(HEIGHT_AROUND_LIST);
    spare.clamp(px(MIN_LIST_HEIGHT), px(MAX_LIST_HEIGHT))
}

/// The bordered box of a list that takes the keyboard; the border says where the focus is.
fn list_frame(focus: &FocusHandle, window: &Window, cx: &App) -> Stateful<Div> {
    let border = if focus.is_focused(window) {
        cx.theme().ring
    } else {
        cx.theme().border
    };
    div()
        .id("share-list")
        .debug_selector(|| "share-list".to_string())
        .key_context(modal::ANSWERS_CONTEXT)
        .track_focus(focus)
        .relative()
        .border_1()
        .border_color(border)
        .rounded(cx.theme().radius)
}

/// Where an arrow, `Home` or `End` takes the highlight; `None` for any other key.
fn moved(key: &str, highlighted: usize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match key {
        "up" => highlighted.saturating_sub(1),
        "down" => (highlighted + 1).min(last),
        "home" => 0,
        "end" => last,
        _ => return None,
    })
}

fn line(text: impl Into<SharedString>) -> Div {
    div().child(text.into())
}

fn footer(error: Option<&str>, buttons: Vec<gpui::AnyElement>, cx: &App) -> Div {
    let error = error.map(|message| {
        div()
            .debug_selector(|| "share-error".to_string())
            .text_sm()
            .text_color(cx.theme().danger)
            .child(SharedString::from(message.to_string()))
    });
    gpui_component::v_flex()
        .w_full()
        .gap_1()
        .children(error)
        .child(h_flex().justify_end().gap_2().pt_2().children(buttons))
}

/// Cancel, or Close once there is nothing left to give up.
fn close_button<T: 'static>(
    label: &'static str,
    focus: &FocusHandle,
    window: &Window,
    cx: &mut Context<T>,
) -> gpui::AnyElement {
    let button = crate::focus::button("share-close", cx)
        .label(label)
        .outline()
        .small()
        .track_focus(focus)
        .on_click(|_, window, cx| window.close_dialog(cx));
    let button = crate::focus::marked(button, focus, window, cx);
    toolbar::tagged("share-close", button).into_any_element()
}

fn primary_button(id: &'static str, label: &'static str, disabled: bool, cx: &App) -> Button {
    use gpui_component::Disableable as _;
    crate::focus::button(id, cx)
        .label(label)
        .primary()
        .small()
        .disabled(disabled)
}

/// What a dialog of this module needs to open the same way.
trait ShareContent: gpui::Render + Sized + 'static {
    fn title(&self) -> &'static str;
    /// Where the focus goes as the dialog opens.
    fn first_focus(&self) -> FocusHandle;
    /// `Enter`: true once the dialog can close.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool;
    fn render_footer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div;
}

fn open_dialog<T: ShareContent>(dialog: Entity<T>, window: &mut Window, cx: &mut App) {
    let initial_focus = std::cell::Cell::new(true);
    modal::open(window, cx, move |shell, window, cx| {
        let focus = dialog.read(cx).first_focus();
        modal::focus_on_open(&initial_focus, &focus, window, cx);
        let footer = dialog.update(cx, |dialog, cx| dialog.render_footer(window, cx));
        let title = dialog.read(cx).title();
        let on_ok = dialog.clone();
        shell
            .title(title)
            .w(px(DIALOG_WIDTH))
            .overlay_closable(false)
            .on_ok(move |_, window, cx| on_ok.update(cx, |dialog, cx| dialog.submit(window, cx)))
            .child(dialog.clone())
            .footer(footer)
    });
}
