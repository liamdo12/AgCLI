//! The app's settings: one typed, versioned struct with a section per Settings page.
//!
//! `settings.json` (version 2) looks like
//! `{ "version": 2, "general": { … }, "appearance": { … }, … }`. Missing keys take their
//! defaults; unknown keys are kept in the file and reported, never deleted (a newer
//! AgCLI may have written them). Files without `version` are the flat version-1 layout
//! and are migrated (see [`migrate`]).

mod descriptors;
mod file;
mod migrate;

use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::GroupColor;

pub use descriptors::{Control, DESCRIPTORS, Section, SettingDescriptor};
pub use file::{FileProblem, LoadedSettings, load_settings, merge_into, parse_settings, write_settings};
pub use migrate::{CURRENT_VERSION, migrate};

pub const MIN_FONT_SIZE: f32 = 9.0;
pub const MAX_FONT_SIZE: f32 = 24.0;
pub const MIN_LINE_SPACING: f32 = 1.0;
pub const MAX_LINE_SPACING: f32 = 2.0;
pub const MIN_SIDEBAR_WIDTH: f32 = 220.0;
pub const MAX_SIDEBAR_WIDTH: f32 = 400.0;
pub const MIN_LONG_COMMAND_SECONDS: u32 = 5;
pub const MAX_LONG_COMMAND_SECONDS: u32 = 300;
pub const MIN_WARN_PERCENT: u8 = 50;
pub const MAX_WARN_PERCENT: u8 = 95;
pub const MIN_MEMORY_CAP_MB: u32 = 64;
pub const MAX_MEMORY_CAP_MB: u32 = 4096;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// File format version; written by the app.
    pub version: u32,
    pub general: General,
    pub appearance: Appearance,
    pub tabs: Tabs,
    pub keyboard: Keyboard,
    pub notifications: Notifications,
    pub claude: Claude,
    pub advanced: Advanced,
}

// ---------------------------------------------------------------- General

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct General {
    /// Shell program; empty or absent uses `$SHELL`.
    pub shell: Option<String>,
    /// Start the shell as a login shell (`-l`), so PATH matches Terminal.app.
    pub login_shell: bool,
    pub new_tab_folder: NewTabFolder,
    pub on_launch: OnLaunch,
    /// Ask before closing a tab that is running a program.
    pub confirm_close_running: bool,
    /// Look for a newer release on GitHub at most once a day.
    pub check_for_updates: bool,
}

impl Default for General {
    fn default() -> Self {
        Self {
            shell: None,
            login_shell: true,
            new_tab_folder: NewTabFolder::GroupFolder,
            on_launch: OnLaunch::Restore,
            confirm_close_running: true,
            check_for_updates: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum NewTabFolder {
    Home,
    /// The group's folder, else the focused tab's folder.
    GroupFolder,
    /// The focused tab's current folder.
    CurrentFolder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum OnLaunch {
    Restore,
    NewTab,
}

// ---------------------------------------------------------------- Appearance

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Appearance {
    /// `dark`, `light`, `system` (match macOS), or `custom:<name>` for a file in `themes/`.
    pub theme: String,
    pub font_family: String,
    pub font_size: f32,
    /// Line height as a multiple of the font size.
    pub line_spacing: f32,
    pub ligatures: bool,
    pub cursor_shape: CursorShape,
    /// Blinks unless macOS Reduce Motion is on.
    pub cursor_blink: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            font_family: "JetBrains Mono".into(),
            font_size: 13.0,
            line_spacing: 1.5,
            ligatures: false,
            cursor_shape: CursorShape::Block,
            cursor_blink: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
}

// ---------------------------------------------------------------- Tabs & groups

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Tabs {
    pub position: TabPosition,
    pub hover_preview: bool,
    /// Show the last lines of output in the hover card (off for screen sharing).
    pub preview_shows_output: bool,
    pub preview_delay: PreviewDelay,
    /// Most tabs on screen at once (1–4).
    pub max_on_screen: u8,
    pub new_tab_placement: NewTabPlacement,
    pub status_icons: bool,
    pub sidebar_width: f32,
    pub start_collapsed: bool,
    pub group_presets: Vec<GroupPreset>,
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            position: TabPosition::Vertical,
            hover_preview: true,
            preview_shows_output: true,
            preview_delay: PreviewDelay::HalfSecond,
            max_on_screen: 4,
            new_tab_placement: NewTabPlacement::EndOfGroup,
            status_icons: true,
            sidebar_width: 280.0,
            start_collapsed: false,
            group_presets: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum TabPosition {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PreviewDelay {
    Instant,
    HalfSecond,
    OneSecond,
}

impl PreviewDelay {
    pub fn millis(self) -> u64 {
        match self {
            Self::Instant => 0,
            Self::HalfSecond => 500,
            Self::OneSecond => 1000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum NewTabPlacement {
    /// After the last tab of the focused tab's group.
    EndOfGroup,
    /// Right after the focused tab.
    AfterFocused,
}

/// A named group template offered by "New group".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GroupPreset {
    pub name: String,
    pub color: GroupColor,
    #[serde(default)]
    pub folder: Option<PathBuf>,
}

// ---------------------------------------------------------------- Keyboard

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Keyboard {
    pub option_as_meta: OptionAsMeta,
    pub secure_keyboard_entry: bool,
}

/// Which Option key(s) send Meta (`ESC` prefix) instead of composing characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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

// ---------------------------------------------------------------- Notifications

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Notifications {
    /// Notify when a tab that is not on screen rings the bell.
    pub bell_hidden: bool,
    pub bounce_dock: bool,
    /// Notify when a long command finishes in a tab that is not on screen.
    pub long_command: bool,
    pub long_command_seconds: u32,
    /// Show bell/error marks on collapsed groups.
    pub collapsed_group_attention: bool,
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            bell_hidden: true,
            bounce_dock: true,
            long_command: true,
            long_command_seconds: 30,
            collapsed_group_attention: true,
        }
    }
}

// ---------------------------------------------------------------- Claude Code

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Claude {
    pub panel_position: PanelPosition,
    pub panel_auto_open: bool,
    /// Panel sections in display order, each shown or hidden.
    pub sections: Vec<PanelSection>,
    pub thinking: ThinkingDisplay,
    pub show_tool_io: bool,
    pub context_warn_percent: u8,
    pub usage_warn_percent: u8,
    pub notify_when_needed: bool,
    pub context_badge: bool,
    pub status_bar_item: bool,
    /// Rewrite Claude Code's theme when ours changes.
    pub theme_sync: bool,
}

impl Default for Claude {
    fn default() -> Self {
        Self {
            panel_position: PanelPosition::Right,
            panel_auto_open: false,
            sections: PanelSectionId::ALL
                .iter()
                .map(|&id| PanelSection { id, visible: true })
                .collect(),
            thinking: ThinkingDisplay::Summary,
            show_tool_io: true,
            context_warn_percent: 80,
            usage_warn_percent: 80,
            notify_when_needed: true,
            context_badge: true,
            status_bar_item: true,
            theme_sync: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PanelPosition {
    Right,
    Bottom,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ThinkingDisplay {
    Off,
    Summary,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PanelSectionId {
    Context,
    Timeline,
    Usage,
    Tools,
    SkillsMcp,
    Subagents,
}

impl PanelSectionId {
    pub const ALL: [Self; 6] = [
        Self::Context,
        Self::Timeline,
        Self::Usage,
        Self::Tools,
        Self::SkillsMcp,
        Self::Subagents,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PanelSection {
    pub id: PanelSectionId,
    pub visible: bool,
}

// ---------------------------------------------------------------- Advanced

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct Advanced {
    pub scrollback: Scrollback,
    /// Memory each tab's history may use before older lines move to disk.
    pub memory_cap_mb: u32,
    /// `TERM` given to programs.
    pub term: String,
    pub shell_integration: bool,
    pub diagnostics: bool,
}

impl Default for Advanced {
    fn default() -> Self {
        Self {
            scrollback: Scrollback::Lines10k,
            memory_cap_mb: 256,
            term: "xterm-256color".into(),
            shell_integration: true,
            diagnostics: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Scrollback {
    #[serde(rename = "1k")]
    Lines1k,
    #[serde(rename = "10k")]
    Lines10k,
    #[serde(rename = "50k")]
    Lines50k,
    #[serde(rename = "100k")]
    Lines100k,
    /// Unlimited: older lines are compressed to disk past the memory cap.
    Unlimited,
}

impl Scrollback {
    /// Lines kept by the in-memory grid. "Unlimited" keeps 1,000,000 until the
    /// compressed on-disk history exists.
    pub fn lines(self) -> usize {
        match self {
            Self::Lines1k => 1_000,
            Self::Lines10k => 10_000,
            Self::Lines50k => 50_000,
            Self::Lines100k => 100_000,
            Self::Unlimited => 1_000_000,
        }
    }

    /// The preset closest above a line count (version-1 files stored a number).
    pub fn from_lines(lines: u64) -> Self {
        match lines {
            0..=1_000 => Self::Lines1k,
            1_001..=10_000 => Self::Lines10k,
            10_001..=50_000 => Self::Lines50k,
            50_001..=100_000 => Self::Lines100k,
            _ => Self::Unlimited,
        }
    }
}

// ---------------------------------------------------------------- validation

impl Settings {
    /// Defaults with the current version stamped.
    pub fn new() -> Self {
        Self {
            version: CURRENT_VERSION,
            ..Self::default()
        }
    }

    /// Line height in points, rounded to whole points like the old `line_height` key.
    pub fn line_height(&self) -> f32 {
        (self.appearance.font_size * self.appearance.line_spacing).round()
    }

    /// Checks ranges and choices. Errors name the key, so the banner can point at it.
    pub fn validate(mut self) -> Result<Self, String> {
        let a = &mut self.appearance;
        if !(MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&a.font_size) {
            return Err(format!(
                "appearance.fontSize must be between {MIN_FONT_SIZE} and {MAX_FONT_SIZE}"
            ));
        }
        if !(MIN_LINE_SPACING..=MAX_LINE_SPACING).contains(&a.line_spacing) {
            return Err(format!(
                "appearance.lineSpacing must be between {MIN_LINE_SPACING} and {MAX_LINE_SPACING}"
            ));
        }
        if a.font_family.trim().is_empty() {
            return Err("appearance.fontFamily must not be empty".into());
        }
        let theme_ok = matches!(a.theme.as_str(), "dark" | "light" | "system")
            || a.theme
                .strip_prefix("custom:")
                .is_some_and(|n| !n.trim().is_empty());
        if !theme_ok {
            return Err(format!(
                "appearance.theme \"{}\" is not dark, light, system or custom:<name>",
                a.theme
            ));
        }
        let t = &self.tabs;
        if !(1..=4).contains(&t.max_on_screen) {
            return Err("tabs.maxOnScreen must be between 1 and 4".into());
        }
        if !(MIN_SIDEBAR_WIDTH..=MAX_SIDEBAR_WIDTH).contains(&t.sidebar_width) {
            return Err(format!(
                "tabs.sidebarWidth must be between {MIN_SIDEBAR_WIDTH} and {MAX_SIDEBAR_WIDTH}"
            ));
        }
        if t.group_presets.iter().any(|p| p.name.trim().is_empty()) {
            return Err("tabs.groupPresets: every preset needs a name".into());
        }
        let n = &self.notifications;
        if !(MIN_LONG_COMMAND_SECONDS..=MAX_LONG_COMMAND_SECONDS).contains(&n.long_command_seconds) {
            return Err(format!(
                "notifications.longCommandSeconds must be between {MIN_LONG_COMMAND_SECONDS} and {MAX_LONG_COMMAND_SECONDS}"
            ));
        }
        let c = &self.claude;
        for (key, value) in [
            ("contextWarnPercent", c.context_warn_percent),
            ("usageWarnPercent", c.usage_warn_percent),
        ] {
            if !(MIN_WARN_PERCENT..=MAX_WARN_PERCENT).contains(&value) {
                return Err(format!(
                    "claude.{key} must be between {MIN_WARN_PERCENT} and {MAX_WARN_PERCENT}"
                ));
            }
        }
        let mut seen = std::collections::HashSet::new();
        if !c.sections.iter().all(|s| seen.insert(s.id)) {
            return Err("claude.sections lists a section twice".into());
        }
        let adv = &self.advanced;
        if !(MIN_MEMORY_CAP_MB..=MAX_MEMORY_CAP_MB).contains(&adv.memory_cap_mb) {
            return Err(format!(
                "advanced.memoryCapMb must be between {MIN_MEMORY_CAP_MB} and {MAX_MEMORY_CAP_MB}"
            ));
        }
        if adv.term.trim().is_empty() || adv.term.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
            return Err("advanced.term must be one word, e.g. xterm-256color".into());
        }
        self.general.shell = self.general.shell.take().filter(|s| !s.trim().is_empty());
        self.version = CURRENT_VERSION;
        Ok(self)
    }

    /// The same settings with another font size, clamped to the allowed range.
    pub fn with_font_size(&self, size: f32) -> Self {
        let mut next = self.clone();
        next.appearance.font_size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        next
    }

    /// JSON schema of `settings.json`.
    pub fn schema_json() -> String {
        let schema = schemars::schema_for!(Settings);
        serde_json::to_string_pretty(&schema).expect("schema serializes") + "\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_versioned() {
        let s = Settings::new().validate().unwrap();
        assert_eq!(s.version, CURRENT_VERSION);
        assert_eq!(s.line_height(), 20.0, "13 pt × 1.5 rounds to the old 20 pt line");
        assert_eq!(s.advanced.scrollback.lines(), 10_000);
        assert_eq!(s.claude.sections.len(), PanelSectionId::ALL.len());
    }

    #[test]
    fn round_trip_keeps_every_value() {
        let mut s = Settings::new();
        s.appearance.theme = "custom:Nord".into();
        s.appearance.cursor_shape = CursorShape::Bar;
        s.tabs.position = TabPosition::Horizontal;
        s.tabs.group_presets.push(GroupPreset {
            name: "Backend".into(),
            color: GroupColor::Green,
            folder: Some("/srv/api".into()),
        });
        s.claude.thinking = ThinkingDisplay::Full;
        s.advanced.scrollback = Scrollback::Unlimited;
        let text = serde_json::to_string_pretty(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back, s);
        assert!(text.contains("\"scrollback\": \"unlimited\""));
        assert!(text.contains("\"fontSize\": 13.0"));
    }

    #[test]
    fn out_of_range_values_name_their_key() {
        let mut s = Settings::new();
        s.appearance.font_size = 40.0;
        assert!(s.clone().validate().unwrap_err().contains("appearance.fontSize"));
        s.appearance.font_size = 13.0;
        s.notifications.long_command_seconds = 2;
        assert!(s.clone().validate().unwrap_err().contains("longCommandSeconds"));
        s.notifications.long_command_seconds = 30;
        s.appearance.theme = "solarized".into();
        assert!(s.validate().unwrap_err().contains("theme"));
    }

    #[test]
    fn scrollback_presets_from_line_counts() {
        assert_eq!(Scrollback::from_lines(500), Scrollback::Lines1k);
        assert_eq!(Scrollback::from_lines(10_000), Scrollback::Lines10k);
        assert_eq!(Scrollback::from_lines(20_000), Scrollback::Lines50k);
        assert_eq!(Scrollback::from_lines(5_000_000), Scrollback::Unlimited);
    }

    #[test]
    fn option_as_meta_sides() {
        assert!(OptionAsMeta::Left.applies(true, false));
        assert!(!OptionAsMeta::Left.applies(false, true));
        assert!(OptionAsMeta::Right.applies(false, true));
        assert!(OptionAsMeta::Both.applies(false, true));
        assert!(!OptionAsMeta::None.applies(true, true));
    }

    /// `assets/settings.schema.json` must match the struct. Regenerate with
    /// `UPDATE_SCHEMA=1 cargo test -p model schema`.
    #[test]
    fn schema_file_is_up_to_date() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/settings.schema.json");
        let schema = Settings::schema_json();
        if std::env::var_os("UPDATE_SCHEMA").is_some() {
            std::fs::write(&path, &schema).unwrap();
        }
        let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            on_disk == schema,
            "assets/settings.schema.json is out of date: run UPDATE_SCHEMA=1 cargo test -p model schema"
        );
    }
}
