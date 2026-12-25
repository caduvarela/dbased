//! A popup menu a view opens itself, under a control.

use gpui::{
    Anchor, App, Context, DismissEvent, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Subscription, Window, anchored,
    deferred, div, px,
};
use gpui_component::menu::PopupMenu;

pub struct Popup {
    menu: Entity<PopupMenu>,
    /// What had the keyboard before, and gets it back.
    pub previous_focus: FocusHandle,
    _dismiss: Subscription,
}

impl Popup {
    /// Builds the menu and gives it the keyboard. `on_dismiss` must drop the popup.
    pub fn open<V: 'static>(
        previous_focus: FocusHandle,
        build: impl FnOnce(PopupMenu) -> PopupMenu,
        on_dismiss: impl Fn(&mut V, &mut Context<V>) + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let focus = previous_focus.clone();
        let menu = PopupMenu::build(window, cx, |menu, _, _| build(menu.action_context(focus)));
        let dismiss = cx.subscribe(&menu, move |view, _, _: &DismissEvent, cx| {
            on_dismiss(view, cx);
        });
        menu.focus_handle(cx).focus(window, cx);
        Self {
            menu,
            previous_focus,
            _dismiss: dismiss,
        }
    }

    pub fn element(&self, _cx: &App) -> impl IntoElement + use<> {
        let anchor = anchored()
            .anchor(Anchor::TopLeft)
            .snap_to_window_with_margin(px(8.0));
        deferred(anchor.child(div().occlude().child(self.menu.clone()))).with_priority(1)
    }
}
