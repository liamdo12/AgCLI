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
        }
    }
}

impl Global for Settings {}
