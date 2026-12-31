//! The `:name` parameters have their color in the text, and lose it with their colon.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{active_editor, launch};
use crate::editor_panel::EditorPanel;

fn colored(panel: &Entity<EditorPanel>, cx: &mut VisualTestContext) -> Vec<String> {
    panel.read_with(cx, |panel, cx| panel.colored_parameters(cx))
}

#[gpui::test]
fn parameters_are_colored_wherever_they_stand(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let panel = active_editor(&workspace, cx);
    let scripts: [(&str, &[&str]); 5] = [
        ("select :id, a || :b from t limit :c", &[":id", ":b", ":c"]),
        (
            "select * from t where a>:since and b in (:s)",
            &[":since", ":s"],
        ),
        ("select x::int, '10:30', \":a\" from t -- :b", &[]),
        ("select 1", &[]),
        ("select 1;\nselect :last", &[":last"]),
    ];
    for (script, expected) in scripts {
        panel.update_in(cx, |panel, window, cx| panel.set_text(script, window, cx));
        cx.run_until_parked();
        assert_eq!(colored(&panel, cx), expected, "{script}");
    }
}

#[gpui::test]
fn the_color_follows_the_typing(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let panel = active_editor(&workspace, cx);
    panel.update_in(cx, |panel, window, cx| panel.focus(window, cx));
    cx.simulate_input("select :id");
    cx.run_until_parked();
    assert_eq!(colored(&panel, cx), [":id"]);
    cx.simulate_input("s, 1");
    cx.run_until_parked();
    assert_eq!(colored(&panel, cx), [":ids"]);
    panel.update_in(cx, |panel, window, cx| panel.set_text("id", window, cx));
    cx.run_until_parked();
    assert!(colored(&panel, cx).is_empty());
}

#[gpui::test]
fn a_long_text_is_colored_after_a_pause(cx: &mut TestAppContext) {
    let (workspace, cx) = launch(cx);
    let panel = active_editor(&workspace, cx);
    let script = format!("{}select :id", "select 1;\n".repeat(30_000));
    panel.update_in(cx, |panel, window, cx| panel.set_text(&script, window, cx));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(colored(&panel, cx), [":id"]);
}
