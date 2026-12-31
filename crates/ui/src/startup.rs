//! What went wrong before the window existed, told to the user in their language. The
//! binary finds these out; the words are the UI's.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupNotice {
    /// Passwords are only kept while the app runs (docs/PROJECT.md 5.1).
    KeychainUnavailable { reason: String },
    /// Saved connections go to a temporary file.
    NoConfigDirectory { reason: String },
    /// The installer of an update left the earlier version in place.
    UpdateNotInstalled { version: String, log: String },
}

impl StartupNotice {
    pub fn message(&self) -> String {
        match self {
            Self::KeychainUnavailable { reason } => {
                tr!("startup.keychain_unavailable", reason = reason)
            }
            Self::NoConfigDirectory { reason } => {
                tr!("startup.no_config_directory", reason = reason)
            }
            Self::UpdateNotInstalled { version, log } => {
                tr!("startup.update_not_installed", version = version, log = log)
            }
        }
    }
}

use dbased_commands::SavedWindow;
use gpui::{Bounds, Pixels, WindowBounds, point, px, size};

/// How much of a restored window must be on a display (docs/PROJECT.md 18.4).
const VISIBLE_PART: f32 = 100.0;

/// The saved window, unless it would not be reachable on the displays that are connected.
pub fn restored_window_bounds(
    saved: SavedWindow,
    displays: &[Bounds<Pixels>],
) -> Option<WindowBounds> {
    let (left, top, width, height) = saved.bounds?;
    if width < VISIBLE_PART || height < VISIBLE_PART {
        return None;
    }
    let bounds = Bounds::new(point(px(left), px(top)), size(px(width), px(height)));
    let reachable = displays.iter().any(|display| {
        let shared = bounds.intersect(display);
        shared.size.width >= px(VISIBLE_PART) && shared.size.height >= px(VISIBLE_PART)
    });
    if !reachable {
        return None;
    }
    Some(if saved.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(left: f32, maximized: bool) -> SavedWindow {
        SavedWindow {
            bounds: Some((left, 10.0, 800.0, 600.0)),
            maximized,
        }
    }

    #[test]
    fn a_window_returns_when_enough_of_it_is_on_a_display() {
        let display = [Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(1920.0), px(1080.0)),
        )];

        let on_screen = restored_window_bounds(saved(1800.0, false), &display);
        let maximized = restored_window_bounds(saved(100.0, true), &display);
        let off_screen = restored_window_bounds(saved(1830.0, false), &display);

        assert!(matches!(on_screen, Some(WindowBounds::Windowed(_))));
        assert!(matches!(maximized, Some(WindowBounds::Maximized(_))));
        assert_eq!(off_screen, None);
        assert_eq!(
            restored_window_bounds(SavedWindow::default(), &display),
            None
        );
    }
}
