//! Settings from `settings.json` in the data folder, reloaded when the file changes.
//! Missing keys use defaults; unknown keys and bad values are reported (the last
//! good settings stay in effect).

use std::path::{Path, PathBuf};

use gpui::Global;
use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = "settings.json";

/// Which Option key(s) send Meta (`ESC` prefix) instead of composing characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionAsMeta {
    #[default]
    None,
    Left,
    Right,
    Both,
}

impl OptionAsMeta {
    /// Whether a key pressed with these Option keys held should send Meta.
    pub fn applies(self, left_option: bool, right_option: bool) -> bool {
        match self {
            Self::None => false,
            Self::Both => left_option || right_option,
            Self::Left => left_option,
            Self::Right => right_option,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    #[serde(rename = "font_family")]
    pub terminal_font_family: String,
    #[serde(rename = "font_size")]
    pub terminal_font_size: f32,
    #[serde(rename = "line_height")]
    pub terminal_line_height: f32,
    /// Only "dark" exists for now.
    pub theme: String,
    /// Shell program; `None` uses `$SHELL`.
    pub shell: Option<String>,
    pub option_as_meta: OptionAsMeta,
    /// Post a macOS notification when a hidden tab rings its bell.
    pub bell_notifications: bool,
    /// Inject the zsh/bash/fish integration (status and folder reporting).
    pub shell_integration: bool,
    pub scrollback_lines: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            terminal_font_family: theme::font::TERMINAL.to_owned(),
            terminal_font_size: theme::size::TERMINAL_FONT,
            terminal_line_height: theme::size::TERMINAL_LINE_HEIGHT,
            theme: "dark".to_owned(),
            shell: None,
            option_as_meta: OptionAsMeta::None,
            bell_notifications: true,
            shell_integration: true,
            scrollback_lines: 10_000,
        }
    }
}

impl Global for Settings {}

/// Font sizes ⌘+ / ⌘− can reach.
pub const MIN_FONT_SIZE: f32 = 8.0;
pub const MAX_FONT_SIZE: f32 = 32.0;
/// Scrollback is capped so a typo cannot exhaust memory.
pub const MAX_SCROLLBACK: usize = 1_000_000;

impl Settings {
    /// Parses `settings.json` text. Errors name the problem for the status bar.
    pub fn parse(json: &str) -> Result<Self, String> {
        if json.trim().is_empty() {
            return Ok(Self::default());
        }
        let settings: Settings = serde_json::from_str(json).map_err(|e| e.to_string())?;
        settings.validate()
    }

    fn validate(mut self) -> Result<Self, String> {
        if self.theme != "dark" {
            return Err(format!(
                "theme \"{}\" is not available (only \"dark\")",
                self.theme
            ));
        }
        if !(MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&self.terminal_font_size) {
            return Err(format!(
                "font_size must be between {MIN_FONT_SIZE} and {MAX_FONT_SIZE}"
            ));
        }
        if self.terminal_line_height < self.terminal_font_size
            || self.terminal_line_height > self.terminal_font_size * 3.0
        {
            return Err("line_height must be between font_size and 3 × font_size".to_owned());
        }
        if self.terminal_font_family.trim().is_empty() {
            return Err("font_family must not be empty".to_owned());
        }
        self.scrollback_lines = self.scrollback_lines.min(MAX_SCROLLBACK);
        self.shell = self.shell.filter(|s| !s.trim().is_empty());
        Ok(self)
    }

    /// The file written when there is none yet: every setting with its default.
    pub fn default_file() -> String {
        serde_json::to_string_pretty(&Settings::default()).expect("settings serialize") + "\n"
    }

    /// The same settings with another font size; the line height keeps its proportion.
    pub fn with_font_size(&self, size: f32) -> Self {
        let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        let ratio = self.terminal_line_height / self.terminal_font_size;
        Settings {
            terminal_font_size: size,
            terminal_line_height: (size * ratio).round(),
            ..self.clone()
        }
    }
}

/// Where `settings.json` lives.
pub fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

/// Reads the settings file (defaults if it does not exist).
pub fn load(path: &Path) -> Result<Settings, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Settings::parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(e.to_string()),
    }
}

/// The last problem found in `settings.json`, shown in the status bar.
#[derive(Clone, Debug, Default)]
pub struct SettingsProblem(pub Option<String>);

impl Global for SettingsProblem {}

/// ⌘+ / ⌘− (`Some(±1)`) and ⌘0 (`None`, back to the size in settings.json).
pub fn change_font_size(delta: Option<f32>, cx: &mut gpui::App) {
    let current = cx.try_global::<Settings>().cloned().unwrap_or_default();
    let next = match delta {
        Some(d) => current.with_font_size(current.terminal_font_size + d),
        None => {
            let file = cx
                .try_global::<SettingsFile>()
                .and_then(|f| load(&f.0).ok())
                .unwrap_or_default();
            current.with_font_size(file.terminal_font_size)
        }
    };
    cx.set_global(next);
    cx.refresh_windows();
}

/// Path of the settings file in use (set at startup).
#[derive(Clone, Debug)]
pub struct SettingsFile(pub PathBuf);

impl Global for SettingsFile {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_size_is_clamped_and_line_height_scales() {
        let s = Settings::default();
        assert_eq!(s.with_font_size(26.0).terminal_line_height, 40.0);
        assert_eq!(s.with_font_size(100.0).terminal_font_size, MAX_FONT_SIZE);
        assert_eq!(s.with_font_size(1.0).terminal_font_size, MIN_FONT_SIZE);
    }

    #[test]
    fn default_file_round_trips_and_lists_every_setting() {
        let text = Settings::default_file();
        assert_eq!(Settings::parse(&text).unwrap(), Settings::default());
        for key in [
            "font_family",
            "font_size",
            "line_height",
            "theme",
            "shell",
            "option_as_meta",
            "bell_notifications",
            "shell_integration",
            "scrollback_lines",
        ] {
            assert!(
                text.contains(&format!("\"{key}\"")),
                "{key} missing from the default file"
            );
        }
    }

    #[test]
    fn partial_files_use_defaults_for_missing_keys() {
        let s =
            Settings::parse(r#"{ "font_size": 15, "line_height": 22, "option_as_meta": "left" }"#).unwrap();
        assert_eq!(s.terminal_font_size, 15.0);
        assert_eq!(s.option_as_meta, OptionAsMeta::Left);
        assert_eq!(s.scrollback_lines, 10_000);
        assert_eq!(Settings::parse("  ").unwrap(), Settings::default());
    }

    #[test]
    fn problems_are_reported() {
        assert!(Settings::parse("{").is_err());
        assert!(
            Settings::parse(r#"{ "fontsize": 14 }"#)
                .unwrap_err()
                .contains("fontsize"),
            "typos are caught"
        );
        assert!(Settings::parse(r#"{ "theme": "light" }"#).is_err());
        assert!(Settings::parse(r#"{ "font_size": 2 }"#).is_err());
        assert!(Settings::parse(r#"{ "option_as_meta": "middle" }"#).is_err());
        assert_eq!(
            Settings::parse(r#"{ "scrollback_lines": 999999999 }"#)
                .unwrap()
                .scrollback_lines,
            MAX_SCROLLBACK
        );
    }

    #[test]
    fn option_as_meta_sides() {
        assert!(OptionAsMeta::Left.applies(true, false));
        assert!(!OptionAsMeta::Left.applies(false, true));
        assert!(OptionAsMeta::Right.applies(false, true));
        assert!(OptionAsMeta::Both.applies(false, true));
        assert!(!OptionAsMeta::None.applies(true, true));
    }

    #[test]
    fn missing_file_means_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(&dir.path().join(FILE_NAME)).unwrap(), Settings::default());
    }
}
