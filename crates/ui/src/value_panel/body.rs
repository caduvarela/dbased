//! The value itself: text in a read-only editor, hex rows, a picture, or a word about it.

use std::ops::Range;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, accesskit,
    canvas, div, img, px, uniform_list,
};
use gpui_component::{ActiveTheme as _, h_flex, input::Editor, v_flex};

use super::ValuePanel;
use crate::value_view::{hex, present::Body};

/// Narrower than this, a hex row holds 8 bytes instead of 16.
const WIDE_HEX: f32 = 540.0;
/// What the old content looks like while the next one is on its way.
const DIMMED: f32 = 0.45;

impl ValuePanel {
    pub(super) fn render_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let content = self.render_content(cx);
        let width = canvas(
            {
                let panel = cx.entity().downgrade();
                move |bounds, _, cx| {
                    let panel = panel.clone();
                    cx.defer(move |cx| {
                        panel
                            .update(cx, |panel, cx| panel.resized(bounds.size.width, cx))
                            .ok();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let dimmed = self.follow.is_behind() && self.shown.is_some();
        let mut body = div()
            .debug_selector(|| "value-body".to_string())
            .relative()
            .flex_1()
            .min_h_0()
            .child(width)
            .child(div().size_full().child(content));
        if dimmed {
            body = body.opacity(DIMMED);
        }
        body.into_any_element()
    }

    fn resized(&mut self, width: gpui::Pixels, cx: &mut Context<Self>) {
        let was_wide = f32::from(self.width) >= WIDE_HEX;
        self.width = width;
        if was_wide != (f32::from(width) >= WIDE_HEX) {
            cx.notify();
        }
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(error) = &self.error {
            return word(error.clone(), cx);
        }
        if self.header.is_none() {
            return word(crate::i18n::text("value.no_cell").to_string(), cx);
        }
        let Some(shown) = &self.shown else {
            let loading = if self.is_slow {
                crate::i18n::text("value.loading")
            } else {
                ""
            };
            return word(loading.to_string(), cx);
        };
        if self.is_slow {
            return word(crate::i18n::text("value.loading").to_string(), cx);
        }
        if shown.is_default {
            return word(crate::i18n::text("value.default").to_string(), cx);
        }
        match &shown.presented.body {
            Body::Null => word("NULL".to_string(), cx),
            Body::Empty => word(crate::i18n::text("value.empty_text").to_string(), cx),
            Body::Failed => word(crate::i18n::text("value.cannot_be_shown").to_string(), cx),
            Body::Text(_) => div()
                .debug_selector(|| "value-text".to_string())
                .size_full()
                .child(
                    Editor::new(&self.editor)
                        .readonly(true)
                        .bordered(false)
                        .size_full(),
                )
                .into_any_element(),
            Body::Hex(bytes) => {
                self.render_hex(bytes.clone(), shown.presented.told.uuid.as_ref(), cx)
            }
            Body::Image(picture) => match &self.image {
                Some(image) => div()
                    .debug_selector(|| "value-image".to_string())
                    .size_full()
                    .p_2()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        // @NOTE: never enlarged; a large one shrinks to the panel.
                        img(image.clone())
                            .w(px(picture.pixels.width() as f32))
                            .h(px(picture.pixels.height() as f32))
                            .max_w_full()
                            .max_h_full()
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element(),
                None => word(String::new(), cx),
            },
        }
    }

    fn render_hex(
        &self,
        bytes: Arc<[u8]>,
        uuid: Option<&String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let per_row = if f32::from(self.width) >= WIDE_HEX {
            16
        } else {
            8
        };
        let count = hex::row_count(bytes.len(), per_row);
        let rows = uniform_list(
            "value-hex",
            count,
            cx.processor(move |_, range: Range<usize>, _, cx| {
                let muted = cx.theme().muted_foreground;
                range
                    .filter_map(|index| Some((index, hex::row(&bytes, index, per_row)?)))
                    .map(|(index, row)| {
                        let read = format!("{} {} {}", row.offset, row.hex, row.ascii);
                        h_flex()
                            .id(("value-hex-row", index))
                            .role(accesskit::Role::Label)
                            .aria_label(SharedString::from(read))
                            .gap_3()
                            .px_2()
                            .whitespace_nowrap()
                            .child(
                                div()
                                    .text_color(muted)
                                    .child(SharedString::from(row.offset)),
                            )
                            .child(SharedString::from(row.hex))
                            .child(div().text_color(muted).child(SharedString::from(row.ascii)))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.hex_scroll)
        .flex_1()
        .w_full();
        let uuid = uuid.map(|uuid| {
            let line = tr!("value.uuid", uuid = uuid);
            div().px_2().py_1().child(SharedString::from(line))
        });
        v_flex()
            .debug_selector(|| "value-hex-rows".to_string())
            .size_full()
            .py_1()
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(cx.theme().mono_font_size)
            .children(uuid)
            .child(rows)
            .into_any_element()
    }
}

fn word(text: String, cx: &mut Context<ValuePanel>) -> AnyElement {
    v_flex()
        .debug_selector(|| "value-word".to_string())
        .size_full()
        .items_center()
        .justify_center()
        .p_3()
        .text_sm()
        .text_center()
        .text_color(cx.theme().muted_foreground)
        .child(SharedString::from(text))
        .into_any_element()
}
