//! A popup menu a view opens itself, at a point or under a control.

use gpui::{
    Anchor, App, Context, DismissEvent, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Subscription, Window,
    anchored, deferred, div, px,
};
use gpui_component::menu::PopupMenu;

/// Kept free above the tallest menu, where the title bar and its menu words are, and below
/// it. A menu under a word of the bar never has to slide up over it.
const AROUND_A_MENU: Pixels = px(50.);

/// The height past which a menu scrolls inside, so that it never leaves the window.
pub fn tallest_menu(window: &Window) -> Pixels {
    window.viewport_size().height - AROUND_A_MENU
}

/// Keeps a menu inside the window at any size.
pub fn fit(menu: PopupMenu, window: &Window) -> PopupMenu {
    menu.scrollable(true).max_h(tallest_menu(window))
}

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
        // @NOTE: the library caps a long menu at half the window, which would hide its last
        // entries while there is room for all of them.
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            build(fit(menu.action_context(focus), window), window, cx)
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
        let content = div()
            .debug_selector(|| "popup".to_string())
            .occlude()
            .child(self.menu.clone());
        deferred(anchor.child(content))
            .with_priority(gpui_base::layer_priority(gpui_base::POPUP_PRIORITY))
    }
}
