//! Settings the views read. Loaded from `settings.json` later; defaults for now.

use gpui::Global;

/// Which Option key(s) send Meta (`ESC` prefix) instead of composing characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OptionAsMeta {
    #[default]
    None,
    Left,
    Right,
    Both,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub terminal_font_family: String,
    pub terminal_font_size: f32,
    pub terminal_line_height: f32,
    pub option_as_meta: OptionAsMeta,
    pub scrollback_lines: usize,
    /// Shell program; `None` uses `$SHELL`.
    pub shell: Option<String>,
    /// Inject the zsh/bash/fish integration (status and folder reporting).
    pub shell_integration: bool,
    /// Post a macOS notification when a hidden tab rings its bell.
    pub bell_notifications: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            terminal_font_family: theme::font::TERMINAL.to_owned(),
            terminal_font_size: theme::size::TERMINAL_FONT,
            terminal_line_height: theme::size::TERMINAL_LINE_HEIGHT,
            option_as_meta: OptionAsMeta::None,
            scrollback_lines: 10_000,
            shell: None,
            shell_integration: true,
            bell_notifications: true,
        }
    }
}

impl Global for Settings {}

/// Font sizes ⌘+ / ⌘− can reach.
pub const MIN_FONT_SIZE: f32 = 8.0;
pub const MAX_FONT_SIZE: f32 = 32.0;

impl Settings {
    /// The same settings with another font size; the line height keeps its proportion.
    pub fn with_font_size(&self, size: f32) -> Self {
        let defaults = Settings::default();
        let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        let ratio = defaults.terminal_line_height / defaults.terminal_font_size;
        Settings {
            terminal_font_size: size,
            terminal_line_height: (size * ratio).round(),
            ..self.clone()
        }
    }
}

/// ⌘+ / ⌘− (`Some(±1)`) and ⌘0 (`None`, back to the default size).
pub fn change_font_size(delta: Option<f32>, cx: &mut gpui::App) {
    let current = cx.try_global::<Settings>().cloned().unwrap_or_default();
    let size = match delta {
        Some(d) => current.terminal_font_size + d,
        None => Settings::default().terminal_font_size,
    };
    cx.set_global(current.with_font_size(size));
    cx.refresh_windows();
}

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
}
