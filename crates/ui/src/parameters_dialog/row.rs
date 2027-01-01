//! One name of the values dialog: its field, and the word that says what will be sent.

use dbased_commands::{Parameter, ParameterKind, ParameterValue};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, Styled as _, Subscription, WeakEntity,
    Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Sizable as _,
    button::ButtonVariants as _,
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    v_flex,
};
use secrecy::ExposeSecret;

use super::ParametersDialog;
use crate::{
    state::{PromptRow, bare, join_list, parameter_text, split_list},
    toolbar,
};

const NAME_WIDTH: f32 = 130.0;
const WORD_WIDTH: f32 = 112.0;
const LIST_ROWS: usize = 4;
/// A small field, whose first line the name sits beside.
const FIELD_HEIGHT: f32 = 24.0;

/// Several lines for a list, one for the rest and for what shows as dots.
enum Field {
    Line(Entity<InputState>),
    Lines(Entity<TextareaState>),
}

pub(super) struct Row {
    pub name: String,
    list: bool,
    names_object: bool,
    field: Field,
    kind: ParameterKind,
    null: bool,
    /// A list place that takes the whole field as one value.
    one: bool,
    secret: bool,
    /// The empty text was chosen, so an empty field is a value.
    empty_text: bool,
    /// A run found the field empty.
    offered: bool,
    _typing: Subscription,
}

/// What an entry of the menu changes.
#[derive(Debug, Clone, Copy)]
enum Change {
    Kind(ParameterKind),
    Null,
    EmptyText,
    One(bool),
    Secret,
}

/// What a known value puts in a row.
struct Filled {
    text: String,
    kind: ParameterKind,
    null: bool,
    one: bool,
    empty_text: bool,
}

impl Filled {
    fn of(asked: &PromptRow) -> Self {
        let mut filled = Self {
            text: String::new(),
            kind: ParameterKind::Automatic,
            null: false,
            one: false,
            empty_text: false,
        };
        match &asked.value {
            None => {}
            Some(ParameterValue::Null) => filled.null = true,
            Some(ParameterValue::One(value)) => {
                filled.text = value.text.expose_secret().to_string();
                filled.kind = value.kind;
                filled.one = asked.list && filled.text.contains([',', '\n']);
                filled.empty_text = filled.text.is_empty();
            }
            Some(ParameterValue::Many(values)) => {
                filled.text = join_list(values.iter().map(|value| value.text.expose_secret()));
                filled.kind = values.first().map_or(filled.kind, |value| value.kind);
            }
        }
        filled
    }
}

impl Row {
    pub fn new(
        index: usize,
        asked: &PromptRow,
        window: &mut Window,
        cx: &mut Context<ParametersDialog>,
    ) -> Self {
        let filled = Filled::of(asked);
        let lines = asked.list && !asked.secret;
        let (field, typing) = new_field(index, lines, asked.secret, &filled.text, window, cx);
        let mut row = Self {
            name: asked.name.clone(),
            list: asked.list,
            names_object: asked.names_object,
            field,
            kind: filled.kind,
            null: filled.null,
            one: filled.one,
            secret: asked.secret,
            empty_text: filled.empty_text,
            offered: false,
            _typing: typing,
        };
        row.describe(window, cx);
        row
    }

    pub fn text(&self, cx: &App) -> String {
        match &self.field {
            Field::Line(input) => input.read(cx).value().to_string(),
            Field::Lines(input) => input.read(cx).value().to_string(),
        }
    }

    #[cfg(feature = "scenarios")]
    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut App) {
        let text = text.to_string();
        match &self.field {
            Field::Line(input) => input.update(cx, |input, cx| input.set_value(text, window, cx)),
            Field::Lines(input) => input.update(cx, |input, cx| input.set_value(text, window, cx)),
        }
        self.offered = false;
    }

    pub fn offer_empty(&mut self) {
        self.offered = true;
    }

    fn several(&self) -> bool {
        self.list && !self.one
    }

    pub fn is_filled(&self, cx: &App) -> bool {
        if self.null || self.empty_text {
            return true;
        }
        let text = self.text(cx);
        if self.several() {
            !split_list(&text).is_empty()
        } else {
            !text.is_empty()
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        match &self.field {
            Field::Line(input) => input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            }),
            Field::Lines(input) => input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            }),
        }
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        let handle = match &self.field {
            Field::Line(input) => input.read(cx).focus_handle(cx),
            Field::Lines(input) => input.read(cx).focus_handle(cx),
        };
        handle.is_focused(window)
    }

    pub fn parameter(&self, cx: &App) -> Parameter {
        let text = self.text(cx);
        let value = if self.null {
            ParameterValue::Null
        } else if self.several() {
            let mut values = split_list(&text);
            if values.is_empty() {
                values.push(String::new());
            }
            let values = values.iter();
            ParameterValue::Many(
                values
                    .map(|value| parameter_text(value, self.kind))
                    .collect(),
            )
        } else {
            ParameterValue::One(parameter_text(&text, self.kind))
        };
        Parameter {
            name: self.name.clone(),
            value,
            secret: self.secret,
        }
    }

    /// The word that says what will be sent.
    fn word(&self, cx: &App) -> String {
        if self.null {
            return "NULL".to_string();
        }
        if self.several() {
            let count = split_list(&self.text(cx)).len();
            if count > 1 {
                return tr_count!("parameters.values", count);
            }
        }
        crate::i18n::text(kind_key(self.kind)).to_string()
    }

    /// What an empty field says it holds.
    fn describe(&mut self, window: &mut Window, cx: &mut App) {
        let placeholder: SharedString = if self.null {
            "NULL".into()
        } else if self.empty_text {
            crate::i18n::text("parameters.empty_text_placeholder").into()
        } else {
            SharedString::default()
        };
        match &self.field {
            Field::Line(input) => input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx);
            }),
            Field::Lines(input) => input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx);
            }),
        }
    }

    fn apply(
        &mut self,
        index: usize,
        change: Change,
        window: &mut Window,
        cx: &mut Context<ParametersDialog>,
    ) {
        let text = self.text(cx);
        match change {
            Change::Kind(kind) => {
                self.kind = kind;
                self.null = false;
            }
            Change::Null => {
                self.null = true;
                self.empty_text = false;
                self.set_field(index, "", window, cx);
            }
            Change::EmptyText => {
                self.null = false;
                self.empty_text = true;
                self.set_field(index, "", window, cx);
            }
            Change::One(one) => {
                self.one = one;
                self.null = false;
            }
            Change::Secret => {
                self.secret = !self.secret;
                self.set_field(index, &text, window, cx);
            }
        }
        self.offered = false;
        self.describe(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn set_field(
        &mut self,
        index: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<ParametersDialog>,
    ) {
        let lines = self.list && !self.secret;
        let (field, typing) = new_field(index, lines, self.secret, text, window, cx);
        self.field = field;
        self._typing = typing;
    }

    /// What typing changes: a value chosen without text gives way to the text.
    fn text_changed(&mut self, window: &mut Window, cx: &mut App) {
        let typed = !self.text(cx).is_empty();
        self.offered = false;
        if typed && (self.null || self.empty_text) {
            self.null = false;
            self.empty_text = false;
            self.describe(window, cx);
        }
    }

    pub fn render(&self, index: usize, cx: &mut Context<ParametersDialog>) -> AnyElement {
        let field = match &self.field {
            Field::Line(input) => Input::new(input).small().into_any_element(),
            Field::Lines(input) => Textarea::new(input).small().into_any_element(),
        };
        let offered = self.offered && !self.is_filled(cx);
        let choices = offered.then(|| {
            let null = choice(index, "parameters-null", "NULL".into(), Change::Null, cx);
            let label = crate::i18n::text("parameters.empty_text").into();
            let empty = choice(index, "parameters-empty", label, Change::EmptyText, cx);
            h_flex().gap_1().child(null).child(empty)
        });
        let name = div()
            .w(px(NAME_WIDTH))
            .flex_shrink_0()
            .h(px(FIELD_HEIGHT))
            .line_height(px(FIELD_HEIGHT))
            .truncate()
            .text_sm()
            .font_family(cx.theme().mono_font_family.clone())
            .child(SharedString::from(bare(&self.name).to_string()));
        let hint = self.names_object.then(|| {
            div()
                .debug_selector(|| "parameter-name-hint".to_string())
                .pl(px(NAME_WIDTH + 8.0))
                .text_xs()
                .text_color(cx.theme().warning)
                .child(crate::i18n::text("parameters.not_a_name"))
        });
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(name)
                    .child(div().flex_1().min_w_0().child(field))
                    .children(choices)
                    .child(self.menu(index, cx)),
            )
            .children(hint)
            .into_any_element()
    }

    fn menu(&self, index: usize, cx: &mut Context<ParametersDialog>) -> gpui::Div {
        let dialog = cx.weak_entity();
        let kind = (!self.null).then_some(self.kind);
        let (null, secret) = (self.null, self.secret);
        let one = self.list.then_some(self.one);
        let button = crate::focus::button(("parameter-kind", index), cx)
            .label(self.word(cx))
            .dropdown_caret(true)
            .ghost()
            .small()
            .w_full()
            .dropdown_menu(move |menu, _, _| {
                let entry = |menu: PopupMenu, label: &'static str, checked, change| {
                    menu.item(item(&dialog, index, label, checked, change))
                };
                let kinds = [
                    (ParameterKind::Automatic, "parameters.menu_automatic"),
                    (ParameterKind::Text, "parameters.menu_text"),
                    (ParameterKind::Number, "parameters.menu_number"),
                ];
                let menu = kinds.into_iter().fold(menu, |menu, (option, key)| {
                    let checked = kind == Some(option);
                    entry(menu, crate::i18n::text(key), checked, Change::Kind(option))
                });
                let menu = entry(menu, "NULL", null, Change::Null);
                let menu = match one {
                    Some(one) => {
                        let menu = menu.separator();
                        let single = crate::i18n::text("parameters.menu_one");
                        let menu = entry(menu, single, one, Change::One(true));
                        let several = crate::i18n::text("parameters.menu_several");
                        entry(menu, several, !one, Change::One(false))
                    }
                    None => menu,
                };
                let label = crate::i18n::text("parameters.menu_secret");
                entry(menu.separator(), label, secret, Change::Secret)
            });
        toolbar::tagged("parameter-kind", button)
            .w(px(WORD_WIDTH))
            .flex_shrink_0()
    }
}

fn item(
    dialog: &WeakEntity<ParametersDialog>,
    index: usize,
    label: &'static str,
    checked: bool,
    change: Change,
) -> PopupMenuItem {
    let dialog = dialog.clone();
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(move |_, window, cx| {
            let updated = dialog.update(cx, |dialog, cx| {
                if let Some(row) = dialog.rows.get_mut(index) {
                    row.apply(index, change, window, cx);
                }
            });
            // @NOTE: the dialog can have closed under its menu; there is nothing to change then.
            drop(updated);
        })
}

fn choice(
    index: usize,
    selector: &'static str,
    label: SharedString,
    change: Change,
    cx: &mut Context<ParametersDialog>,
) -> gpui::Div {
    let button = crate::focus::button((selector, index), cx)
        .label(label)
        .outline()
        .small()
        .on_click(cx.listener(move |dialog, _, window, cx| {
            if let Some(row) = dialog.rows.get_mut(index) {
                row.apply(index, change, window, cx);
            }
        }));
    toolbar::tagged(selector, button)
}

fn kind_key(kind: ParameterKind) -> &'static str {
    match kind {
        ParameterKind::Automatic => "parameters.automatic",
        ParameterKind::Text => "parameters.text",
        ParameterKind::Number => "parameters.number",
    }
}

fn new_field(
    index: usize,
    lines: bool,
    secret: bool,
    text: &str,
    window: &mut Window,
    cx: &mut Context<ParametersDialog>,
) -> (Field, Subscription) {
    let text = text.to_string();
    if lines {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .submit_on_enter(true)
                .auto_grow(1, LIST_ROWS)
                .default_value(text)
        });
        let typing = cx.subscribe_in(&input, window, move |dialog, _, event, window, cx| {
            follow(dialog, index, event, window, cx);
        });
        return (Field::Lines(input), typing);
    }
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .masked(secret)
            .default_value(text)
    });
    let typing = cx.subscribe_in(&input, window, move |dialog, _, event, window, cx| {
        follow(dialog, index, event, window, cx);
    });
    (Field::Line(input), typing)
}

fn follow(
    dialog: &mut ParametersDialog,
    index: usize,
    event: &InputEvent,
    window: &mut Window,
    cx: &mut Context<ParametersDialog>,
) {
    if !matches!(event, InputEvent::Change) {
        return;
    }
    if let Some(row) = dialog.rows.get_mut(index) {
        row.text_changed(window, cx);
        cx.notify();
    }
}
