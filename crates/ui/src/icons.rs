//! The icons the app uses beyond the component library's own set.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

gpui_kit_assets::icon_assets!(
    ExtraIcons,
    [
        CircleSlash,
        Columns3,
        Database,
        Layers,
        Download,
        FastForward,
        FilePlus,
        ListPlus,
        ListRestart,
        ListX,
        LockOpen,
        MoveHorizontal,
        Pencil,
        Plug,
        SquareFunction,
        Table,
        Trash,
        Unplug,
    ]
);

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
        for icon in [IconName::Plug, IconName::Play] {
            assert!(AppAssets.load(&icon.path()).unwrap().is_some());
        }
    }
}
