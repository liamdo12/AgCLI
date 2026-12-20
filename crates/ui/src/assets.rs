//! Icons embedded in the binary and served to GPUI's `svg()` element.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

pub struct Assets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[
            $((concat!("icons/", $name, ".svg"), include_bytes!(concat!("../../../assets/icons/", $name, ".svg")))),*
        ];
    };
}

icons![
    "bell",
    "check",
    "chevron",
    "close",
    "error",
    "folder",
    "folder-plus",
    "gear",
    "more",
    "plus",
    "prompt",
    "search",
    "needs-you",
    "sidebar",
    "split"
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}

/// Paths of the bundled icons.
pub mod icon {
    pub const BELL: &str = "icons/bell.svg";
    pub const CHECK: &str = "icons/check.svg";
    pub const CHEVRON: &str = "icons/chevron.svg";
    pub const CLOSE: &str = "icons/close.svg";
    pub const ERROR: &str = "icons/error.svg";
    pub const FOLDER: &str = "icons/folder.svg";
    pub const FOLDER_PLUS: &str = "icons/folder-plus.svg";
    pub const GEAR: &str = "icons/gear.svg";
    pub const MORE: &str = "icons/more.svg";
    pub const NEEDS_YOU: &str = "icons/needs-you.svg";
    pub const PLUS: &str = "icons/plus.svg";
    pub const PROMPT: &str = "icons/prompt.svg";
    pub const SEARCH: &str = "icons/search.svg";
    pub const SIDEBAR: &str = "icons/sidebar.svg";
    pub const SPLIT: &str = "icons/split.svg";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_path_loads() {
        for path in [
            icon::BELL,
            icon::CHECK,
            icon::CHEVRON,
            icon::CLOSE,
            icon::ERROR,
            icon::FOLDER,
            icon::FOLDER_PLUS,
            icon::GEAR,
            icon::MORE,
            icon::NEEDS_YOU,
            icon::PLUS,
            icon::PROMPT,
            icon::SEARCH,
            icon::SIDEBAR,
            icon::SPLIT,
        ] {
            let bytes = Assets
                .load(path)
                .unwrap()
                .unwrap_or_else(|| panic!("{path} missing"));
            assert!(bytes.starts_with(b"<svg"), "{path}");
        }
        assert!(Assets.load("icons/nope.svg").unwrap().is_none());
    }
}
