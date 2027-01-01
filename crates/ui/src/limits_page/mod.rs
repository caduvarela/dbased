//! The "Limits" page of the settings (docs/PROJECT.md Part 24): every number the user may
//! change, one row each. A value is taken on Enter, when its field loses the focus, and when
//! the dialog closes.

mod row;
pub(crate) mod texts;

use dbased_commands::{LIMIT_SPECS, LimitKey, LimitSpec, Limits};
use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::ButtonVariants as _,
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};

use crate::{modal, toolbar, workspace::Workspace};

/// The list scrolls past this height, or less in a short window.
const LIST_HEIGHT: f32 = 520.0;
/// What the dialog takes above and below the list.
const AROUND_THE_LIST: f32 = 240.0;

struct Field {
    spec: &'static LimitSpec,
    input: Entity<InputState>,
}

pub struct LimitsPage {
    workspace: Entity<Workspace>,
    filter: Entity<InputState>,
    fields: Vec<Field>,
    /// The key whose typed value was moved into its range.
    adjusted: Option<LimitKey>,
    /// The values the fields were last filled with.
    shown: Limits,
    _subscriptions: Vec<Subscription>,
}

impl LimitsPage {
    pub fn new(workspace: Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let limits = workspace.read(cx).limits(cx);
        let filter = cx
            .new(|cx| InputState::new(window, cx).placeholder(crate::i18n::text("limits.filter")));
        let mut subscriptions = vec![cx.subscribe(&filter, |_, _, _: &InputEvent, cx| {
            cx.notify();
        })];
        let fields: Vec<Field> = LIMIT_SPECS
            .iter()
            .map(|spec| {
                let value = limits.get(spec.key).to_string();
                let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
                subscriptions.push(cx.subscribe_in(
                    &input,
                    window,
                    move |page, _, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                            page.commit(spec.key, window, cx);
                        }
                    },
                ));
                Field { spec, input }
            })
            .collect();
        let state = workspace.read(cx).state().clone();
        subscriptions.push(cx.observe_in(&state, window, |page, _, window, cx| {
            page.follow(window, cx);
        }));
        Self {
            workspace,
            filter,
            fields,
            adjusted: None,
            shown: limits,
            _subscriptions: subscriptions,
        }
    }

    /// Takes what every field holds, before the page goes away.
    pub fn commit_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed: Vec<_> = self.fields.iter().map(|field| field.spec.key).collect();
        for key in typed {
            self.commit(key, window, cx);
        }
    }

    fn commit(&mut self, key: LimitKey, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.iter().find(|field| field.spec.key == key) else {
            return;
        };
        let input = field.input.clone();
        let text = input.read(cx).value();
        let current = self.workspace.read(cx).limits(cx).get(key);
        // @NOTE: an untouched field must not clear the note of the one just adjusted.
        if text.as_str() == current.to_string() {
            return;
        }
        let mut value = current;
        if let Some(typed) = parse_number(&text) {
            value = Limits::default().with(key, typed).get(key);
            self.adjusted = (value != typed).then_some(key);
        }
        // @NOTE: a lower history limit is asked about first, so the field shows what is still
        // in force until the answer.
        if value != current {
            self.change(vec![(key, value)], cx);
        }
        let in_force = self.workspace.read(cx).limits(cx).get(key);
        input.update(cx, |input, cx| {
            input.set_value(in_force.to_string(), window, cx);
        });
        cx.notify();
    }

    fn change(&mut self, changes: Vec<(LimitKey, u64)>, cx: &mut Context<Self>) {
        self.workspace.update(cx, |workspace, cx| {
            workspace.change_limits(changes, cx);
        });
    }

    fn reset_all(&mut self, cx: &mut Context<Self>) {
        let current = self.workspace.read(cx).limits(cx);
        let changes = Limits::default().changes_from(&current);
        self.adjusted = None;
        self.change(changes, cx);
    }

    /// Fills the fields again after the values in force changed.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let limits = self.workspace.read(cx).limits(cx);
        if limits == self.shown {
            return;
        }
        for field in &self.fields {
            let key = field.spec.key;
            if limits.get(key) != self.shown.get(key) {
                let value = limits.get(key).to_string();
                field.input.update(cx, |input, cx| {
                    input.set_value(value, window, cx);
                });
            }
        }
        self.shown = limits;
        cx.notify();
    }

    fn matches(&self, spec: &LimitSpec, wanted: &str) -> bool {
        wanted.is_empty()
            || spec.name.contains(wanted)
            || texts::name(spec.key).to_lowercase().contains(wanted)
            || texts::group(spec.group).to_lowercase().contains(wanted)
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let unchanged = self.workspace.read(cx).limits(cx) == Limits::default();
        let reset_all = crate::focus::button("limits-reset-all", cx)
            .label(crate::i18n::text("limits.reset_all"))
            .ghost()
            .small()
            .disabled(unchanged)
            .on_click(cx.listener(|page, _, _, cx| page.reset_all(cx)));
        h_flex()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .debug_selector(|| "limits-filter".to_string())
                    .child(Input::new(&self.filter).small().cleanable(true)),
            )
            .child(toolbar::tagged("limits-reset-all", reset_all))
    }
}

/// Digits, with or without the separators of thousands: "200000", "200,000", "200.000".
fn parse_number(text: &str) -> Option<u64> {
    let text = text.trim();
    let groups: Vec<&str> = text.split([',', '.', ' ', '_']).collect();
    let grouped = groups.iter().skip(1).all(|group| group.len() == 3);
    let digits = groups.concat();
    let only_digits = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    if !grouped || !only_digits {
        return None;
    }
    // @NOTE: a number too large to hold is above every range.
    Some(digits.parse().unwrap_or(u64::MAX))
}

impl Render for LimitsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wanted = self.filter.read(cx).value().trim().to_lowercase();
        let header = self.header(cx);
        let mut rows = Vec::new();
        let mut group = None;
        for field in &self.fields {
            if !self.matches(field.spec, &wanted) {
                continue;
            }
            if group != Some(field.spec.group) {
                group = Some(field.spec.group);
                rows.push(row::group_title(field.spec.group, cx).into_any_element());
            }
            rows.push(self.row(field, cx).into_any_element());
        }
        let nothing = rows.is_empty().then(|| {
            div()
                .debug_selector(|| "limits-no-match".to_string())
                .py_4()
                .text_color(cx.theme().muted_foreground)
                .child(crate::i18n::text("limits.no_match"))
        });
        let height = (window.viewport_size().height - px(AROUND_THE_LIST))
            .max(px(160.0))
            .min(px(LIST_HEIGHT));
        let page = modal::answer_from_fields(v_flex());
        page.gap_2().text_sm().child(header).child(
            v_flex()
                .id("limits-list")
                .h(height)
                .overflow_y_scroll()
                .gap_1()
                .pr_2()
                .children(rows)
                .children(nothing),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::parse_number;

    #[test]
    fn a_number_is_read_with_or_without_thousands_separators() {
        for (text, number) in [
            ("200000", Some(200_000)),
            (" 200,000 ", Some(200_000)),
            ("200.000", Some(200_000)),
            ("1 000 000", Some(1_000_000)),
            ("99999999999999999999999", Some(u64::MAX)),
            ("1.5", None),
            ("-3", None),
            ("", None),
            ("ten", None),
        ] {
            assert_eq!(parse_number(text), number, "{text}");
        }
    }
}
