//! A popup menu a view opens itself, at a point or under a control.

use gpui::{
    Anchor, App, Context, DismissEvent, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Subscription, Window,
    anchored, deferred, div, px,
};
use gpui_component::menu::PopupMenu;

/// Kept free above and below the tallest menu.
const WINDOW_MARGIN: Pixels = px(56.);

pub struct Popup {
    menu: Entity<PopupMenu>,
    /// What had the keyboard before, and gets it back.
    pub previous_focus: FocusHandle,
    position: Option<Point<Pixels>>,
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
        let build = |menu, _: &mut Window, _: &mut Context<PopupMenu>| build(menu);
        Self::open_with(previous_focus, build, on_dismiss, window, cx)
    }

    /// The same for a menu with a submenu, which is built with the window.
    pub fn open_with<V: 'static>(
        previous_focus: FocusHandle,
        build: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
        on_dismiss: impl Fn(&mut V, &mut Context<V>) + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let focus = previous_focus.clone();
        // @NOTE: a long menu becomes scrollable and the library caps it at half the window,
        // which would hide its last entries while there is room for all of them.
        let tallest = window.viewport_size().height - WINDOW_MARGIN;
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            build(menu.action_context(focus).max_h(tallest), window, cx)
        });
        let dismiss = cx.subscribe(&menu, move |view, _, _: &DismissEvent, cx| {
            on_dismiss(view, cx);
        });
        menu.focus_handle(cx).focus(window, cx);
        Self {
            menu,
            previous_focus,
            position: None,
            _dismiss: dismiss,
        }
    }

    /// Opens at a window position instead of where the element sits.
    pub fn at(mut self, position: Point<Pixels>) -> Self {
        self.position = Some(position);
        self
    }

    pub fn element(&self, _cx: &App) -> impl IntoElement + use<> {
        let mut anchor = anchored()
            .anchor(Anchor::TopLeft)
            .snap_to_window_with_margin(px(8.0));
        if let Some(position) = self.position {
            anchor = anchor.position(position);
        }
        // @NOTE: above the dialogs, one of which opens menus of its own.
        deferred(anchor.child(div().occlude().child(self.menu.clone())))
            .with_priority(gpui_base::layer_priority(gpui_base::POPUP_PRIORITY))
    }
}
