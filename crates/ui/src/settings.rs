//! The settings as GPUI globals. The model lives in `model::settings`; this module adds
//! the global wrapper, the file state (for safe writes) and the problem shown to the user.

use std::ops::Deref;
use std::path::{Path, PathBuf};

use gpui::{App, Global};
use model::settings::{self as m, FileProblem};

pub use model::settings::{OptionAsMeta, Settings as Model};

pub const FILE_NAME: &str = "settings.json";

/// The settings in effect (the last good ones if the file is broken).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings(pub m::Settings);

impl Deref for Settings {
    type Target = m::Settings;
    fn deref(&self) -> &m::Settings {
        &self.0
    }
}

impl Global for Settings {}

/// What is wrong with `settings.json`, shown in the status bar and on the Settings screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsProblem(pub Option<Problem>);

impl Global for SettingsProblem {}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub message: String,
    /// True when the file can't be used: the last good settings stay in effect and the
    /// app won't write the file until it is fixed or reset.
    pub blocking: bool,
}

impl Problem {
    pub fn broken(problem: &FileProblem) -> Self {
        Self {
            message: format!("settings.json is not valid ({problem}). Using the last good settings."),
            blocking: true,
        }
    }

    pub fn unknown_keys(keys: &[String]) -> Self {
        Self {
            message: format!(
                "settings.json has settings this version doesn't know (kept): {}",
                keys.join(", ")
            ),
            blocking: false,
        }
    }

    pub fn newer_version() -> Self {
        Self {
            message: "settings.json was written by a newer AgCLI. Changes made here are not saved.".into(),
            blocking: false,
        }
    }
}

/// Path of the settings file in use, and what the app last knew about it.
#[derive(Clone, Debug)]
pub struct SettingsFile {
    pub path: PathBuf,
    /// The file's JSON (after migration); writes merge into it so unknown keys survive.
    pub document: serde_json::Value,
    /// False while the file is broken or from a newer version.
    pub writable: bool,
    /// Bytes of our last write, so the watcher can ignore it.
    pub last_written: Option<Vec<u8>>,
}

impl Global for SettingsFile {}

/// A group's roll-up marks, with "needs you", bell and error hidden when "Attention icons on
/// collapsed groups" is off.
pub fn group_signals(session: &model::Session, group: model::GroupId, cx: &App) -> model::GroupSignals {
    let mut signals = session.group_signals(group);
    if !cx
        .try_global::<Settings>()
        .is_none_or(|s| s.notifications.collapsed_group_attention)
    {
        signals.needs_you = false;
        signals.bell = false;
        signals.error = false;
    }
    signals
}

/// Whether tab rows show status icons (Settings › Tabs & groups).
pub fn status_icons(cx: &App) -> bool {
    cx.try_global::<Settings>().is_none_or(|s| s.tabs.status_icons)
}

/// Where `settings.json` lives.
pub fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

/// ⌘+ / ⌘− (`Some(±1)`) and ⌘0 (`None`, back to the size in settings.json). The change
/// is for this session only; it is not written to the file.
pub fn change_font_size(delta: Option<f32>, cx: &mut App) {
    let current = cx.try_global::<Settings>().cloned().unwrap_or_default();
    let next = match delta {
        Some(d) => current.with_font_size(current.appearance.font_size + d),
        None => {
            let file_size = cx
                .try_global::<SettingsFile>()
                .and_then(|f| m::load_settings(&f.path).ok())
                .map(|l| l.settings.appearance.font_size)
                .unwrap_or(m::Settings::new().appearance.font_size);
            current.with_font_size(file_size)
        }
    };
    cx.set_global(Settings(next));
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_size_is_clamped_and_line_height_follows() {
        let s = m::Settings::new();
        assert_eq!(s.with_font_size(26.0).appearance.font_size, m::MAX_FONT_SIZE);
        assert_eq!(s.with_font_size(1.0).appearance.font_size, m::MIN_FONT_SIZE);
        assert_eq!(s.with_font_size(20.0).line_height(), 30.0);
    }

    #[test]
    fn problems_read_well() {
        let p = Problem::broken(&FileProblem {
            message: "expected `,`".into(),
            line: Some(4),
            column: Some(9),
        });
        assert!(p.blocking);
        assert!(p.message.contains("line 4, column 9"));
        assert!(!Problem::unknown_keys(&["x.y".into()]).blocking);
    }
}
