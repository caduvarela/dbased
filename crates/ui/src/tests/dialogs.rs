//! How every dialog opens: through `crate::modal`, with its motion.

use std::path::Path;

use gpui::TestAppContext;
use gpui_component::{ActiveTheme as _, ThemeMode};

#[gpui::test]
fn every_dialog_opens_through_the_shared_helper(_: &mut TestAppContext) {
    let mut direct = Vec::new();
    find_direct_openings(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut direct,
    );
    assert!(direct.is_empty(), "use crate::modal instead: {direct:?}");
}

fn find_direct_openings(directory: &Path, found: &mut Vec<String>) {
    let entries = std::fs::read_dir(directory).unwrap_or_else(|error| panic!("{error}"));
    for entry in entries {
        let path = entry.unwrap_or_else(|error| panic!("{error}")).path();
        let name = path.file_name().map(|name| name.to_string_lossy());
        if name.is_some_and(|name| name == "modal.rs" || name == "tests") {
            continue;
        }
        if path.is_dir() {
            find_direct_openings(&path, found);
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{error}"));
        if source.contains(".open_dialog(") || source.contains(".open_alert_dialog(") {
            found.push(path.display().to_string());
        }
    }
}

#[gpui::test]
fn the_dialog_motion_survives_a_theme_change(cx: &mut TestAppContext) {
    cx.update(crate::init);
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.update(|cx| crate::theme::show(mode, cx));
        let (duration, dim) = cx.update(|cx| {
            let theme = cx.theme();
            (theme.motion_tokens().duration_normal, theme.overlay.a)
        });
        assert_eq!(duration.as_millis(), 140, "{mode:?}");
        // @NOTE: the workspace draws the dim; one from the theme too would double it.
        assert_eq!(dim, 0.0, "{mode:?}");
    }
}
