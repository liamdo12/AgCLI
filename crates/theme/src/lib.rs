//! Design tokens. Colours are `0xRRGGBB` values read from the active [`Palette`], so this
//! crate has no UI dependency; views convert them with `gpui::rgb`. Sizes, radii and
//! fonts are constants.

use std::sync::RwLock;

/// Every colour the UI uses. Two built-in palettes ([`Palette::DARK`], [`Palette::LIGHT`]);
/// user themes start from one of them and override single colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub is_dark: bool,
    pub bg_app: u32,
    pub bg_chrome: u32,
    pub bg_sidebar: u32,
    pub bg_input: u32,
    pub bg_popover: u32,
    pub sel_focused_tab: u32,
    pub sel_shown_tab: u32,
    pub sel_focused_panel_header: u32,
    pub border_divider: u32,
    pub border_control: u32,
    pub border_popover: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
    pub text_muted: u32,
    pub text_faint: u32,
    pub status_running: u32,
    pub status_error: u32,
    pub status_error_text: u32,
    pub status_bell: u32,
    pub status_idle: u32,
    pub accent: u32,
    pub term_foreground: u32,
    pub term_background: u32,
    pub term_cursor: u32,
    pub term_selection: u32,
    pub term_ansi: [u32; 16],
}

impl Palette {
    pub const DARK: Palette = Palette {
        is_dark: true,
        bg_app: 0x0E1013,
        bg_chrome: 0x121418,
        bg_sidebar: 0x15171B,
        bg_input: 0x1C1F24,
        bg_popover: 0x1A1D22,
        sel_focused_tab: 0x262A31,
        sel_shown_tab: 0x1D2025,
        sel_focused_panel_header: 0x171A1F,
        border_divider: 0x23262C,
        border_control: 0x2A2E35,
        border_popover: 0x2E323A,
        text_primary: 0xE6E8EB,
        text_secondary: 0xC9CDD3,
        text_muted: 0xA9AEB6,
        text_faint: 0x8B9099,
        status_running: 0x4CC38A,
        status_error: 0xF26D6D,
        status_error_text: 0xF28B8B,
        status_bell: 0xF5A524,
        status_idle: 0x8B9099,
        accent: 0x5B9BFF,
        term_foreground: 0xE6E8EB,
        term_background: 0x0E1013,
        term_cursor: 0xE6E8EB,
        term_selection: 0x2F3B52,
        term_ansi: [
            0x3A3F47, 0xF28B8B, 0x4CC38A, 0xF5C46A, 0x7FB4FF, 0xB48CFF, 0x4FD1E0, 0xC9CDD3, //
            0x8B9099, 0xFFA8A8, 0x72D9A6, 0xFFD58A, 0xA6CBFF, 0xCBAEFF, 0x80E2EE, 0xF4F5F7,
        ],
    };

    pub const LIGHT: Palette = Palette {
        is_dark: false,
        bg_app: 0xFFFFFF,
        bg_chrome: 0xF6F7F9,
        bg_sidebar: 0xF1F3F5,
        bg_input: 0xFFFFFF,
        bg_popover: 0xFFFFFF,
        sel_focused_tab: 0xDDE4ED,
        sel_shown_tab: 0xE8ECF1,
        sel_focused_panel_header: 0xEEF1F5,
        border_divider: 0xDDE1E6,
        border_control: 0xC9CFD6,
        border_popover: 0xD3D8DE,
        text_primary: 0x1C1F24,
        text_secondary: 0x353B44,
        text_muted: 0x515862,
        text_faint: 0x5F6670,
        status_running: 0x1F8A4C,
        status_error: 0xCF2F37,
        status_error_text: 0xB4232B,
        status_bell: 0xB7791F,
        status_idle: 0x6B727C,
        accent: 0x0A5BD8,
        term_foreground: 0x1C1F24,
        term_background: 0xFFFFFF,
        term_cursor: 0x1C1F24,
        term_selection: 0xC8D7F0,
        term_ansi: [
            0x1C1F24, 0xB4232B, 0x1A7F37, 0x8A6100, 0x0A5BD8, 0x8E3FC9, 0x0B7A87, 0x5C636E, //
            0x4D545E, 0xA11D24, 0x16702F, 0x7A5600, 0x094FBC, 0x7C33B3, 0x09697A, 0x2E333A,
        ],
    };

    /// Overrides one colour by name (the names user theme files use). Returns false for
    /// an unknown name.
    pub fn set(&mut self, name: &str, hex: u32) -> bool {
        if let Some(i) = name
            .strip_prefix("terminal.ansi.")
            .and_then(|n| n.parse::<usize>().ok())
        {
            return match self.term_ansi.get_mut(i) {
                Some(slot) => {
                    *slot = hex;
                    true
                }
                None => false,
            };
        }
        let slot = match name {
            "bg.app" => &mut self.bg_app,
            "bg.chrome" => &mut self.bg_chrome,
            "bg.sidebar" => &mut self.bg_sidebar,
            "bg.input" => &mut self.bg_input,
            "bg.popover" => &mut self.bg_popover,
            "selection.focusedTab" => &mut self.sel_focused_tab,
            "selection.shownTab" => &mut self.sel_shown_tab,
            "selection.focusedPanelHeader" => &mut self.sel_focused_panel_header,
            "border.divider" => &mut self.border_divider,
            "border.control" => &mut self.border_control,
            "border.popover" => &mut self.border_popover,
            "text.primary" => &mut self.text_primary,
            "text.secondary" => &mut self.text_secondary,
            "text.muted" => &mut self.text_muted,
            "text.faint" => &mut self.text_faint,
            "status.running" => &mut self.status_running,
            "status.error" => &mut self.status_error,
            "status.errorText" => &mut self.status_error_text,
            "status.bell" => &mut self.status_bell,
            "status.idle" => &mut self.status_idle,
            "accent" => &mut self.accent,
            "terminal.foreground" => &mut self.term_foreground,
            "terminal.background" => &mut self.term_background,
            "terminal.cursor" => &mut self.term_cursor,
            "terminal.selection" => &mut self.term_selection,
            _ => return false,
        };
        *slot = hex;
        true
    }

    /// Every name accepted by [`Palette::set`].
    pub fn names() -> Vec<String> {
        let mut names: Vec<String> = [
            "bg.app",
            "bg.chrome",
            "bg.sidebar",
            "bg.input",
            "bg.popover",
            "selection.focusedTab",
            "selection.shownTab",
            "selection.focusedPanelHeader",
            "border.divider",
            "border.control",
            "border.popover",
            "text.primary",
            "text.secondary",
            "text.muted",
            "text.faint",
            "status.running",
            "status.error",
            "status.errorText",
            "status.bell",
            "status.idle",
            "accent",
            "terminal.foreground",
            "terminal.background",
            "terminal.cursor",
            "terminal.selection",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        names.extend((0..16).map(|i| format!("terminal.ansi.{i}")));
        names
    }
}

/// `#rrggbb` (or `rrggbb`) → `0xRRGGBB`.
pub fn parse_hex(text: &str) -> Option<u32> {
    let hex = text.trim().trim_start_matches('#');
    (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}

static ACTIVE: RwLock<Palette> = RwLock::new(Palette::DARK);

/// The palette in effect.
pub fn palette() -> Palette {
    *ACTIVE.read().unwrap_or_else(|e| e.into_inner())
}

/// Switches the palette for the whole app (callers then redraw every window).
pub fn set_palette(palette: Palette) {
    *ACTIVE.write().unwrap_or_else(|e| e.into_inner()) = palette;
}

fn with<T>(f: impl FnOnce(&Palette) -> T) -> T {
    f(&ACTIVE.read().unwrap_or_else(|e| e.into_inner()))
}

/// Background colours.
pub mod bg {
    use super::with;
    pub fn app() -> u32 {
        with(|p| p.bg_app)
    }
    /// Title bar, status bar, panel headers.
    pub fn chrome() -> u32 {
        with(|p| p.bg_chrome)
    }
    pub fn sidebar() -> u32 {
        with(|p| p.bg_sidebar)
    }
    pub fn input() -> u32 {
        with(|p| p.bg_input)
    }
    pub fn popover() -> u32 {
        with(|p| p.bg_popover)
    }
}

pub mod selection {
    use super::with;
    pub fn focused_tab() -> u32 {
        with(|p| p.sel_focused_tab)
    }
    pub fn shown_tab() -> u32 {
        with(|p| p.sel_shown_tab)
    }
    pub fn focused_panel_header() -> u32 {
        with(|p| p.sel_focused_panel_header)
    }
}

pub mod border {
    use super::with;
    pub fn divider() -> u32 {
        with(|p| p.border_divider)
    }
    pub fn control() -> u32 {
        with(|p| p.border_control)
    }
    pub fn popover() -> u32 {
        with(|p| p.border_popover)
    }
}

pub mod text {
    use super::with;
    pub fn primary() -> u32 {
        with(|p| p.text_primary)
    }
    pub fn secondary() -> u32 {
        with(|p| p.text_secondary)
    }
    pub fn muted() -> u32 {
        with(|p| p.text_muted)
    }
    pub fn faint() -> u32 {
        with(|p| p.text_faint)
    }
}

pub mod status {
    use super::with;
    pub fn running() -> u32 {
        with(|p| p.status_running)
    }
    pub fn error() -> u32 {
        with(|p| p.status_error)
    }
    pub fn error_text() -> u32 {
        with(|p| p.status_error_text)
    }
    pub fn bell() -> u32 {
        with(|p| p.status_bell)
    }
    pub fn idle() -> u32 {
        with(|p| p.status_idle)
    }
}

pub fn accent() -> u32 {
    with(|p| p.accent)
}

/// Sizes in logical pixels.
pub mod size {
    pub const TITLE_BAR: f32 = 40.0;
    pub const STATUS_BAR: f32 = 28.0;
    pub const SIDEBAR: f32 = 280.0;
    pub const RAIL: f32 = 60.0;
    pub const TAB_ROW: f32 = 32.0;
    pub const PANEL_HEADER: f32 = 32.0;
    pub const UI_FONT: f32 = 13.0;
    pub const UI_FONT_SMALL: f32 = 11.0;
    pub const TERMINAL_FONT: f32 = 13.0;
    pub const TERMINAL_LINE_HEIGHT: f32 = 20.0;
    /// Position of the native traffic lights inside the 40px title bar.
    pub const TRAFFIC_LIGHTS_X: f32 = 14.0;
    pub const TRAFFIC_LIGHTS_Y: f32 = 13.0;
    /// Width reserved on the left of the title bar for the traffic lights.
    pub const TRAFFIC_LIGHTS_WIDTH: f32 = 78.0;
}

pub mod radius {
    pub const TAB: f32 = 6.0;
    pub const BUTTON: f32 = 6.0;
    pub const SEARCH: f32 = 8.0;
    pub const RAIL_TILE: f32 = 10.0;
    pub const POPOVER: f32 = 12.0;
}

pub mod font {
    pub const UI: &str = "Inter";
    pub const TERMINAL: &str = "JetBrains Mono";
}

/// The eight Chrome-style group colours, in menu order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupColorToken {
    Blue,
    Cyan,
    Green,
    Orange,
    Red,
    Pink,
    Purple,
    Grey,
}

impl GroupColorToken {
    pub const ALL: [GroupColorToken; 8] = [
        Self::Blue,
        Self::Cyan,
        Self::Green,
        Self::Orange,
        Self::Red,
        Self::Pink,
        Self::Purple,
        Self::Grey,
    ];

    pub const fn hex(self) -> u32 {
        match self {
            Self::Blue => 0x5B9BFF,
            Self::Cyan => 0x4FD1E0,
            Self::Green => 0x4CC38A,
            Self::Orange => 0xF5A524,
            Self::Red => 0xF26D6D,
            Self::Pink => 0xF472B6,
            Self::Purple => 0xB48CFF,
            Self::Grey => 0x9AA0A6,
        }
    }

    /// Text colour used on a chip filled with the group colour.
    pub const CHIP_TEXT: u32 = 0x0E1013;
}

/// The tab count on a collapsed group: white bold text on red, the same in both themes.
pub mod count_badge {
    pub const BACKGROUND: u32 = 0xCF2F37;
    pub const TEXT: u32 = 0xFFFFFF;
}

/// Terminal colours: default foreground/background, cursor and the 16 ANSI colours.
pub mod terminal {
    use super::with;
    pub fn foreground() -> u32 {
        with(|p| p.term_foreground)
    }
    pub fn background() -> u32 {
        with(|p| p.term_background)
    }
    pub fn cursor() -> u32 {
        with(|p| p.term_cursor)
    }
    pub fn selection() -> u32 {
        with(|p| p.term_selection)
    }
    /// ANSI 0–15: black, red, green, yellow, blue, magenta, cyan, white, then bright variants.
    pub fn ansi() -> [u32; 16] {
        with(|p| p.term_ansi)
    }
}

/// WCAG relative luminance of an `0xRRGGBB` colour.
pub fn relative_luminance(hex: u32) -> f32 {
    let channel = |shift: u32| {
        let c = ((hex >> shift) & 0xFF) as f32 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

/// WCAG contrast ratio between two colours (1.0 ..= 21.0).
pub fn contrast_ratio(a: u32, b: u32) -> f32 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PALETTES: [(&str, Palette); 2] = [("dark", Palette::DARK), ("light", Palette::LIGHT)];

    #[test]
    fn ansi_colours_meet_contrast_on_terminal_background() {
        for (name, p) in PALETTES {
            // Index 0 (black on dark, the text colour on light) is exempt on dark only.
            let skip = if p.is_dark { 1 } else { 0 };
            for (index, colour) in p.term_ansi.iter().enumerate().skip(skip) {
                let ratio = contrast_ratio(*colour, p.term_background);
                assert!(
                    ratio >= 4.5,
                    "{name}: ANSI {index} #{colour:06X} has contrast {ratio:.2}"
                );
            }
        }
    }

    #[test]
    fn text_colours_meet_contrast_on_app_and_sidebar() {
        for (name, p) in PALETTES {
            for colour in [
                p.text_primary,
                p.text_secondary,
                p.text_muted,
                p.text_faint,
                p.status_error_text,
            ] {
                for bg in [p.bg_app, p.bg_sidebar, p.bg_chrome, p.sel_shown_tab, p.bg_popover] {
                    let ratio = contrast_ratio(colour, bg);
                    assert!(
                        ratio >= 4.5,
                        "{name}: #{colour:06X} on #{bg:06X} has contrast {ratio:.2}"
                    );
                }
            }
        }
    }

    #[test]
    fn focused_tab_row_text_meets_contrast() {
        for (name, p) in PALETTES {
            for colour in [
                p.text_primary,
                p.text_secondary,
                p.text_muted,
                p.status_error_text,
            ] {
                let ratio = contrast_ratio(colour, p.sel_focused_tab);
                assert!(
                    ratio >= 4.5,
                    "{name}: #{colour:06X} on the focused tab has contrast {ratio:.2}"
                );
            }
        }
    }

    #[test]
    fn terminal_text_meets_contrast() {
        for (name, p) in PALETTES {
            assert!(
                contrast_ratio(p.term_foreground, p.term_background) >= 7.0,
                "{name}"
            );
            assert!(
                contrast_ratio(p.term_foreground, p.term_selection) >= 4.5,
                "{name}"
            );
        }
    }

    #[test]
    fn chip_text_is_readable_on_every_group_colour() {
        for c in GroupColorToken::ALL {
            let ratio = contrast_ratio(GroupColorToken::CHIP_TEXT, c.hex());
            assert!(ratio >= 4.5, "{c:?} chip contrast {ratio:.2}");
        }
    }

    #[test]
    fn count_badge_text_is_readable() {
        assert!(contrast_ratio(count_badge::TEXT, count_badge::BACKGROUND) >= 4.5);
    }

    #[test]
    fn overrides_by_name() {
        let mut p = Palette::DARK;
        assert!(p.set("accent", 0x123456));
        assert!(p.set("terminal.ansi.3", 0xABCDEF));
        assert!(!p.set("terminal.ansi.16", 0));
        assert!(!p.set("nope", 0));
        assert_eq!((p.accent, p.term_ansi[3]), (0x123456, 0xABCDEF));
        let mut light = Palette::LIGHT;
        for name in Palette::names() {
            assert!(light.set(&name, 0), "{name} listed but not settable");
        }
        assert_eq!(parse_hex("#88C0D0"), Some(0x88C0D0));
        assert_eq!(parse_hex("88c0d0"), Some(0x88C0D0));
        assert_eq!(parse_hex("#88C0D"), None);
    }

    #[test]
    fn contrast_ratio_extremes() {
        assert!((contrast_ratio(0xFFFFFF, 0x000000) - 21.0).abs() < 0.01);
        assert!((contrast_ratio(0x123456, 0x123456) - 1.0).abs() < 0.001);
    }
}
