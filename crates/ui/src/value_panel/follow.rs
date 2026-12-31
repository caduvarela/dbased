//! From a move in the grid to the value on screen (docs/PROJECT.md 23.4): wait, ask, work in
//! the background, show. One request and one job at a time.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use dbased_commands::{Command, ErrorInfo, LimitKey, RequestId, Value, ValuePart};
use gpui::{AppContext as _, Context, RenderImage, SharedString, Window};
use image::Frame;

use super::{ValuePanel, target, target::Header};
use crate::{
    client,
    state::{CellKey, RowRef},
    value_view::{
        Limits,
        picture::PictureLimits,
        present::{self, Ask, Body, Language, Presented, Rules, ViewAs},
    },
};

/// How long the grid has to rest before the value is asked for.
const MOVE_WAIT: Duration = Duration::from_millis(60);
/// How long before "Loading…" is said.
const SLOW_AFTER: Duration = Duration::from_millis(200);
/// The width of one character of the text, to count the rows it wraps into.
const CHARACTER_WIDTH: f32 = 7.8;
/// The line numbers and the padding beside the text.
const TEXT_MARGINS: f32 = 56.0;

/// A value in memory: one for the whole application.
pub struct Loaded {
    pub key: CellKey,
    pub header: Header,
    pub part: Arc<ValuePart>,
    /// The cell of a new row that the database fills.
    pub is_default: bool,
}

pub struct Shown {
    pub key: CellKey,
    pub part: Arc<ValuePart>,
    pub presented: Presented,
    pub stored: bool,
    pub is_default: bool,
}

/// The background work on the loaded value.
#[derive(Default)]
pub struct Job {
    stop: Option<Arc<AtomicBool>>,
    /// The value or the choice changed while the job ran.
    again: bool,
}

impl ValuePanel {
    /// Looks at the grid again; cheap when the active cell is the same.
    pub(super) fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.changed_target(cx) else {
            return;
        };
        // @NOTE: while moving, the header and the dimmed content already say what they will:
        // drawing the panel again for every cell would cost each frame of the grid.
        let said = self.note.take().is_some() | self.error.take().is_some() | self.is_slow;
        let unchanged = !said
            && self.follow.is_behind()
            && target
                .as_ref()
                .is_some_and(|(_, header)| self.looks_like(header));
        self.load_all = false;
        self.json_level = 0;
        self.is_slow = false;
        self.timers.clear();
        if !unchanged {
            cx.notify();
        }
        let Some((key, header)) = target else {
            self.follow.want(None);
            self.header = None;
            self.loaded = None;
            self.clear_content(window, cx);
            return;
        };
        self.header = Some(header);
        self.follow.want(Some(key));
        self.timers = vec![
            after(MOVE_WAIT, window, cx, |panel, window, cx| {
                if let Some(key) = panel.follow.wait_over() {
                    panel.load(key, window, cx);
                }
            }),
            after(SLOW_AFTER, window, cx, |panel, _, cx| {
                if panel.follow.is_behind() {
                    panel.is_slow = true;
                    cx.notify();
                }
            }),
        ];
    }

    /// Whether drawing `header` shows what is on screen: the row is not written there.
    fn looks_like(&self, header: &Header) -> bool {
        self.header.as_ref().is_some_and(|shown| {
            shown.column == header.column
                && shown.type_name == header.type_name
                && shown.is_edited == header.is_edited
        })
    }

    pub(super) fn load(&mut self, key: CellKey, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(staged) = &key.staged {
            let value = target::staged_value(staged);
            let is_default = value.is_none();
            let value = value.unwrap_or(Value::Null);
            let part = ValuePart::of(&value, u64::MAX);
            self.follow.took(key.clone());
            self.take(key, part, is_default, window, cx);
            return;
        }
        let RowRef::Loaded(row) = key.row else {
            return;
        };
        let limits = self.state.read(cx).limits;
        let limit = if self.load_all {
            limits.viewer_load_all_bytes()
        } else {
            limits.viewer_load_bytes()
        };
        let request = self.state.update(cx, |state, _| state.new_request());
        let command = Command::FetchValue {
            request,
            result: key.result,
            row,
            column: key.column,
            limit,
        };
        self.follow.sent(request, key);
        client::dispatch(&self.sink, &self.state, vec![command], cx);
    }

    /// Opens the save prompt for the active cell, now or once its value is here.
    pub fn save_when_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown.is_some() && self.is_current() {
            self.save_as(window, cx);
        } else {
            self.save_when_shown = true;
        }
    }

    /// Takes the answer to a `FetchValue`; `false` when it is not this panel's.
    pub fn answered(
        &mut self,
        request: RequestId,
        answer: Result<ValuePart, ErrorInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(is_current) = self.follow.answered(request) else {
            return false;
        };
        if !is_current {
            if let Some(key) = self.follow.next() {
                self.load(key, window, cx);
            }
            return true;
        }
        let Some(key) = self.follow.wanted().cloned() else {
            return true;
        };
        match answer {
            Ok(part) => self.take(key, part, false, window, cx),
            Err(error) => {
                self.loaded = None;
                self.clear_content(window, cx);
                self.error = Some(crate::i18n::error_message(&error));
                cx.notify();
            }
        }
        true
    }

    fn take(
        &mut self,
        key: CellKey,
        part: ValuePart,
        is_default: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(header) = self.header.clone() else {
            return;
        };
        self.loaded = Some(Loaded {
            key,
            header,
            part: Arc::new(part),
            is_default,
        });
        self.prepare(window, cx);
    }

    /// Works out what to show of the loaded value, off the UI thread.
    pub(super) fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(stop) = &self.job.stop {
            stop.store(true, Ordering::Relaxed);
            self.job.again = true;
            return;
        }
        let Some(loaded) = &self.loaded else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.job.stop = Some(stop.clone());
        let limits = self.state.read(cx).limits;
        let rules = Rules {
            limits: Limits {
                output_bytes: limits.viewer_format_bytes(),
                screen_rows: limits.count(LimitKey::ViewerLines),
                ..Limits::default()
            },
            picture: PictureLimits {
                pixels: limits.get(LimitKey::ViewerImageMegapixels) * 1_000_000,
                ..PictureLimits::default()
            },
        };
        let part = loaded.part.clone();
        let type_name = loaded.header.type_name.clone();
        let view = self.view_of(loaded.key.column);
        let stored = self.stored;
        let json_level = self.json_level;
        let columns = (f32::from(self.width) - TEXT_MARGINS) / CHARACTER_WIDTH;
        let wrap_columns = columns.max(20.0) as usize;
        let key = loaded.key.clone();
        let is_default = loaded.is_default;
        let work = cx.background_spawn(async move {
            let ask = Ask {
                value: &part.value,
                type_name: &type_name,
                is_cut: part.is_cut(),
                view,
                stored,
                json_level,
                wrap_columns,
            };
            let presented = present::present(ask, &rules, &|| stop.load(Ordering::Relaxed));
            Shown {
                key,
                part,
                presented,
                stored,
                is_default,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let shown = work.await;
            this.update_in(cx, |panel, window, cx| panel.finished(shown, window, cx))
                .ok();
        })
        .detach();
    }

    fn finished(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        self.job.stop = None;
        if std::mem::take(&mut self.job.again) {
            self.prepare(window, cx);
            return;
        }
        // @NOTE: a cell already left is never shown; the header is about another one.
        if self.follow.wanted() == Some(&shown.key) {
            self.show(shown, window, cx);
        }
    }

    fn show(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        let is_another_cell = self.shown.as_ref().is_none_or(|old| old.key != shown.key);
        self.release_image(window);
        let (text, language) = match &shown.presented.body {
            Body::Text(words) => (SharedString::from(words.shown.clone()), words.language),
            _ => (SharedString::default(), Language::Plain),
        };
        if let Body::Image(picture) = &shown.presented.body {
            let frame = Frame::new(picture.pixels.clone());
            self.image = Some(Arc::new(RenderImage::new(vec![frame])));
        }
        self.set_text(text, language, window, cx);
        if is_another_cell {
            self.hex_scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
        }
        self.shown = Some(shown);
        self.is_slow = false;
        cx.notify();
        if std::mem::take(&mut self.save_when_shown) {
            self.save_as(window, cx);
        }
    }

    fn set_text(
        &mut self,
        text: SharedString,
        language: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let grammar = match language {
            Language::Plain => "text",
            Language::Json => "json",
            Language::Markup => "html",
        };
        let changed = std::mem::replace(&mut self.language, language) != language;
        self.editor.update(cx, |editor, cx| {
            if changed {
                editor.set_highlighter(grammar, cx);
            }
            editor.set_value(text, window, cx);
            editor.set_selected_range(0..0, cx);
        });
    }

    fn clear_content(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = None;
        self.release_image(window);
        self.set_text(SharedString::default(), Language::Plain, window, cx);
    }

    /// The "View as" of a column of this result.
    pub(super) fn view_of(&self, column: u32) -> ViewAs {
        let Some(loaded) = &self.loaded else {
            return ViewAs::Auto;
        };
        let choices = self.choices.borrow();
        let view = choices.get(&(loaded.key.result, column));
        view.copied().unwrap_or_default()
    }

    pub fn choose_view(&mut self, view: ViewAs, window: &mut Window, cx: &mut Context<Self>) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        let cell = (loaded.key.result, loaded.key.column);
        self.choices.borrow_mut().insert(cell, view);
        self.stored = false;
        self.json_level = 0;
        self.note = None;
        cx.notify();
        self.prepare(window, cx);
    }

    pub(super) fn toggle_stored(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stored = !self.stored;
        self.json_level = 0;
        self.note = None;
        cx.notify();
        self.prepare(window, cx);
    }

    /// Opens one more level of JSON inside strings, on screen only.
    pub(super) fn read_as_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.json_level = self.json_level.saturating_add(1);
        self.note = None;
        cx.notify();
        self.prepare(window, cx);
    }

    /// Back to the value as it was shown.
    pub(super) fn show_original(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.json_level = 0;
        self.note = None;
        cx.notify();
        self.prepare(window, cx);
    }

    pub(super) fn load_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_all = true;
        self.is_slow = false;
        if let Some(key) = self.follow.reload() {
            self.load(key, window, cx);
        }
        cx.notify();
    }

    /// Whether what is on screen belongs to the cell the header names.
    pub(super) fn is_current(&self) -> bool {
        let shown = self.shown.as_ref().map(|shown| &shown.key);
        shown == self.follow.wanted()
    }

    pub(super) fn shows_text(&self) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|shown| matches!(shown.presented.body, Body::Text(_)))
    }
}

fn after(
    wait: Duration,
    window: &mut Window,
    cx: &mut Context<ValuePanel>,
    then: impl FnOnce(&mut ValuePanel, &mut Window, &mut Context<ValuePanel>) + 'static,
) -> gpui::Task<()> {
    let timer = cx.background_executor().timer(wait);
    cx.spawn_in(window, async move |this, cx| {
        timer.await;
        this.update_in(cx, |panel, window, cx| then(panel, window, cx))
            .ok();
    })
}
