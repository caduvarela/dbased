//! Underlines in the editor where the server said the last run failed.

#[cfg(test)]
use gpui::App;
use gpui::Context;
use gpui_component::{
    highlighter::{Diagnostic, DiagnosticSeverity},
    input::{InputEvent, RopeExt as _},
};

use super::EditorPanel;

impl EditorPanel {
    /// Makes the editor's diagnostics match the tab's marker.
    pub(super) fn sync_error_underline(&mut self, cx: &mut Context<Self>) {
        let marker = self.state.read(cx).markers.get(self.tab);
        let serial = marker.map(|marker| marker.serial);
        if serial == self.shown_error {
            return;
        }
        let marker = marker.cloned();
        self.shown_error = serial;
        self.editor.update(cx, |editor, cx| {
            // @NOTE: the script may have been edited while it ran.
            let marker = marker.filter(|marker| editor.value().as_ref() == marker.script);
            let diagnostic = marker.map(|marker| {
                let start = editor.text().offset_to_position(marker.range.start);
                let end = editor.text().offset_to_position(marker.range.end);
                Diagnostic::new(start..end, marker.message).with_severity(DiagnosticSeverity::Error)
            });
            let Some(diagnostics) = editor.diagnostics_mut() else {
                return;
            };
            diagnostics.clear();
            if let Some(diagnostic) = diagnostic {
                diagnostics.push(diagnostic);
            }
            cx.notify();
        });
    }

    /// An edit makes the error position meaningless.
    pub(super) fn on_editor_event(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        // @NOTE: the run buttons follow whether there is anything to run.
        cx.notify();
        let tab = self.tab;
        self.state.update(cx, |state, cx| {
            if state.markers.clear(tab) {
                cx.notify();
            }
        });
    }

    /// The underlined text and its message.
    #[cfg(test)]
    pub fn underlined(&self, cx: &App) -> Vec<(String, String)> {
        let editor = self.editor.read(cx);
        let script = editor.value();
        let Some(diagnostics) = editor.diagnostics() else {
            return Vec::new();
        };
        diagnostics
            .iter()
            .map(|entry| {
                (
                    script[entry.range.clone()].to_string(),
                    entry.message.to_string(),
                )
            })
            .collect()
    }
}
