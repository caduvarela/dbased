//! The icons the app uses beyond the component library's own set.

use std::borrow::Cow;

use gpui::{
    AssetSource, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, div,
};
use gpui_component::tooltip::Tooltip;

gpui_kit_assets::icon_assets!(
    ExtraIcons,
    [
        CircleSlash,
        Type,
        ToggleLeft,
        KeyRound,
        Hash,
        Calendar,
        CalendarClock,
        Braces,
        Command,
        FileCode,
        Search,
        Columns3,
        Database,
        Layers,
        Download,
        ExternalLink,
        FastForward,
        FilePlus,
        ListOrdered,
        ListPlus,
        ListRestart,
        ListX,
        LockOpen,
        Moon,
        MoveHorizontal,
        PanelRight,
        Pencil,
        PencilOff,
        Plug,
        Save,
        Sigma,
        SquareFunction,
        Sun,
        Table,
        Trash,
        Unplug,
        User,
        Users,
        Zap,
    ]
);

/// Wraps a mark that has no text of its own, so that hovering it says what it means.
pub fn with_hint(
    id: impl Into<ElementId>,
    hint: impl Into<SharedString>,
    mark: impl IntoElement,
) -> Stateful<Div> {
    let hint = hint.into();
    div()
        .id(id)
        .tooltip(move |window, cx| {
            let hint = hint.clone();
            Tooltip::element(move |_, _| {
                div()
                    .debug_selector(|| "hint".to_string())
                    .child(hint.clone())
            })
            .build(window, cx)
        })
        .child(mark)
}

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit_assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut paths = gpui_kit_assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use gpui_kit_assets::IconName;

    use super::*;

    #[test]
    fn extra_and_library_icons_both_load() {
        for icon in [
            IconName::Plug,
            IconName::Play,
            IconName::Save,
            IconName::PencilOff,
            IconName::Zap,
            IconName::ListOrdered,
            IconName::CalendarClock,
            IconName::User,
            IconName::Users,
            IconName::SquareFunction,
            IconName::SquareTerminal,
        ] {
            assert!(AppAssets.load(&icon.path()).unwrap().is_some());
        }
    }
}
