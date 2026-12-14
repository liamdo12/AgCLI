//! Puts the chosen theme into effect: dark, light, "system" (follows macOS), or a user
//! theme from `themes/<name>.json` in the data folder:
//!
//! ```json
//! { "base": "dark", "colors": { "accent": "#88C0D0", "terminal.background": "#2E3440" } }
//! ```
//!
//! Colour names are those of [`theme::Palette::set`]. Unknown names and bad colours are
//! skipped (and logged); a missing or broken file falls back to its base or dark.

use std::path::{Path, PathBuf};

use gpui::{App, WindowAppearance};
use theme::Palette;

use crate::settings::Settings;

pub const THEMES_DIR: &str = "themes";

/// User theme names found in `<data>/themes/*.json`, sorted.
pub fn custom_themes(data_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(data_dir.join(THEMES_DIR))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names
}

/// Reads a user theme. Errors are reported as text for the log.
pub fn load_custom(path: &Path) -> Result<Palette, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse_custom(&text)
}

pub fn parse_custom(text: &str) -> Result<Palette, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut palette = match value.get("base").and_then(|b| b.as_str()) {
        Some("light") => Palette::LIGHT,
        _ => Palette::DARK,
    };
    if let Some(colors) = value.get("colors").and_then(|c| c.as_object()) {
        for (name, colour) in colors {
            let applied = colour
                .as_str()
                .and_then(theme::parse_hex)
                .is_some_and(|hex| palette.set(name, hex));
            if !applied {
                tracing::warn!(name, "theme colour skipped (unknown name or not #rrggbb)");
            }
        }
    }
    Ok(palette)
}

/// The palette for a `theme` setting value.
pub fn palette_for(theme: &str, system_dark: bool, data_dir: &Path) -> Palette {
    match theme {
        "light" => Palette::LIGHT,
        "system" if !system_dark => Palette::LIGHT,
        "dark" | "system" => Palette::DARK,
        other => match other.strip_prefix("custom:") {
            Some(name) => {
                let path: PathBuf = data_dir.join(THEMES_DIR).join(format!("{name}.json"));
                load_custom(&path).unwrap_or_else(|error| {
                    tracing::warn!(%error, theme = name, "theme not loaded, using dark");
                    Palette::DARK
                })
            }
            None => Palette::DARK,
        },
    }
}

fn system_is_dark(cx: &App) -> bool {
    matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

/// Applies the theme from the settings (and the macOS appearance for "system"). Redraws
/// every window when the palette changed.
pub fn apply(cx: &mut App) {
    let theme = cx
        .try_global::<Settings>()
        .map(|s| s.appearance.theme.clone())
        .unwrap_or_else(|| "dark".into());
    let palette = palette_for(&theme, system_is_dark(cx), &crate::store::data_dir());
    if palette != theme::palette() {
        theme::set_palette(palette);
        cx.refresh_windows();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_and_system_themes() {
        let dir = std::path::Path::new("/nonexistent");
        assert_eq!(palette_for("dark", false, dir), Palette::DARK);
        assert_eq!(palette_for("light", true, dir), Palette::LIGHT);
        assert_eq!(palette_for("system", true, dir), Palette::DARK);
        assert_eq!(palette_for("system", false, dir), Palette::LIGHT);
        assert_eq!(palette_for("custom:missing", false, dir), Palette::DARK);
    }

    #[test]
    fn custom_themes_override_a_base() {
        let p = parse_custom(
            r##"{"base":"light","colors":{"accent":"#112233","bogus":"#000000","text.primary":"red"}}"##,
        )
        .unwrap();
        assert!(!p.is_dark);
        assert_eq!(p.accent, 0x112233);
        assert_eq!(
            p.text_primary,
            Palette::LIGHT.text_primary,
            "bad colours are skipped"
        );
        assert!(parse_custom("{ nope").is_err());
    }

    #[test]
    fn custom_themes_are_listed_from_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(THEMES_DIR)).unwrap();
        std::fs::write(dir.path().join("themes/Nord.json"), r#"{"base":"dark"}"#).unwrap();
        std::fs::write(dir.path().join("themes/readme.txt"), "x").unwrap();
        assert_eq!(custom_themes(dir.path()), vec!["Nord".to_owned()]);
        let p = palette_for("custom:Nord", false, dir.path());
        assert_eq!(p, Palette::DARK);
    }
}
