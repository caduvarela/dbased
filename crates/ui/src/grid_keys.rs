//! The keys that move and extend a grid's selection beyond the plain arrows (docs/PROJECT.md
//! 22.2). They are not listed in the palette, as the arrows are not.

use gpui::{App, KeyBinding, actions};

actions!(
    grid,
    [
        ExtendUp,
        ExtendDown,
        ExtendLeft,
        ExtendRight,
        ExtendHome,
        ExtendEnd,
        ExtendPageUp,
        ExtendPageDown,
        JumpToTop,
        JumpToBottom,
        ExtendToTop,
        ExtendToBottom,
    ]
);

/// A grid that has no open field: there the same keys act on its text.
const CONTEXT: Option<&str> = Some("DataTable && !Input");

macro_rules! secondary {
    ($keys:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $keys)
        } else {
            concat!("ctrl-", $keys)
        }
    };
}

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("shift-up", ExtendUp, CONTEXT),
        KeyBinding::new("shift-down", ExtendDown, CONTEXT),
        KeyBinding::new("shift-left", ExtendLeft, CONTEXT),
        KeyBinding::new("shift-right", ExtendRight, CONTEXT),
        KeyBinding::new("shift-home", ExtendHome, CONTEXT),
        KeyBinding::new("shift-end", ExtendEnd, CONTEXT),
        KeyBinding::new("shift-pageup", ExtendPageUp, CONTEXT),
        KeyBinding::new("shift-pagedown", ExtendPageDown, CONTEXT),
        KeyBinding::new(secondary!("up"), JumpToTop, CONTEXT),
        KeyBinding::new(secondary!("down"), JumpToBottom, CONTEXT),
        KeyBinding::new(secondary!("shift-up"), ExtendToTop, CONTEXT),
        KeyBinding::new(secondary!("shift-down"), ExtendToBottom, CONTEXT),
    ]);
}
