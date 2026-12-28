//! A tab dragged to another group takes the keyboard with it.

use gpui::{Context, Window};
use gpui_component::dock::BasePanel;

/// Whether the dock has put the panel in a group before.
#[derive(Debug, Default)]
pub struct Placed(bool);

impl Placed {
    /// For `on_added_to`. The dock tells a dragged panel that it arrived and nothing else, while
    /// the group it left shows another tab, which takes the focus.
    pub fn arrived<P: BasePanel>(&mut self, window: &mut Window, cx: &mut Context<P>) {
        if !std::mem::replace(&mut self.0, true) {
            return;
        }
        let panel = cx.entity();
        // @NOTE: a frame later, after the group it left has told its new tab.
        window.on_next_frame(move |window, cx| {
            panel.update(cx, |panel, cx| panel.set_active(true, window, cx));
        });
    }
}
