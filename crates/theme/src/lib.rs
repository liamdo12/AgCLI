//! Design tokens for the dark theme. Colours are `0xRRGGBB` values so this crate has
//! no UI dependency; views convert them with `gpui::rgb`.

/// Background colours.
pub mod bg {
    pub const APP: u32 = 0x0E1013;
    /// Title bar, status bar and panel headers.
    pub const CHROME: u32 = 0x121418;
    pub const SIDEBAR: u32 = 0x15171B;
    pub const INPUT: u32 = 0x1C1F24;
    pub const POPOVER: u32 = 0x1A1D22;
}

/// Selection and focus colours.
pub mod selection {
    pub const FOCUSED_TAB: u32 = 0x262A31;
    pub const SHOWN_TAB: u32 = 0x1D2025;
    pub const FOCUSED_PANEL_HEADER: u32 = 0x171A1F;
}

pub mod border {
    pub const DIVIDER: u32 = 0x23262C;
    pub const CONTROL: u32 = 0x2A2E35;
    pub const POPOVER: u32 = 0x2E323A;
}

pub mod text {
    //! Faint text reaches 4.5:1 on every background except the focused tab row
    //! (4.49:1), so rows on [`super::selection::FOCUSED_TAB`] use [`MUTED`] for meta text.
    pub const PRIMARY: u32 = 0xE6E8EB;
    pub const SECONDARY: u32 = 0xC9CDD3;
    pub const MUTED: u32 = 0xA9AEB6;
    pub const FAINT: u32 = 0x8B9099;
}

pub mod status {
    pub const RUNNING: u32 = 0x4CC38A;
    pub const ERROR: u32 = 0xF26D6D;
    pub const ERROR_TEXT: u32 = 0xF28B8B;
    pub const BELL: u32 = 0xF5A524;
    pub const IDLE: u32 = 0x8B9099;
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

/// Terminal colours: default foreground/background, cursor and the 16 ANSI colours.
pub mod terminal {
    pub const FOREGROUND: u32 = 0xE6E8EB;
    pub const BACKGROUND: u32 = 0x0E1013;
    pub const CURSOR: u32 = 0xE6E8EB;
    pub const SELECTION: u32 = 0x2F3B52;

    /// ANSI 0–15: black, red, green, yellow, blue, magenta, cyan, white, then bright variants.
    pub const ANSI: [u32; 16] = [
        0x3A3F47, 0xF28B8B, 0x4CC38A, 0xF5C46A, 0x7FB4FF, 0xB48CFF, 0x4FD1E0, 0xC9CDD3, //
        0x8B9099, 0xFFA8A8, 0x72D9A6, 0xFFD58A, 0xA6CBFF, 0xCBAEFF, 0x80E2EE, 0xF4F5F7,
    ];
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

    #[test]
    fn ansi_colours_meet_contrast_on_terminal_background() {
        // Index 0 (black) is meant to sit near the background, so it is exempt.
        for (index, colour) in terminal::ANSI.iter().enumerate().skip(1) {
            let ratio = contrast_ratio(*colour, terminal::BACKGROUND);
            assert!(ratio >= 4.5, "ANSI {index} #{colour:06X} has contrast {ratio:.2}");
        }
    }

    #[test]
    fn text_colours_meet_contrast_on_app_and_sidebar() {
        for colour in [
            text::PRIMARY,
            text::SECONDARY,
            text::MUTED,
            text::FAINT,
            status::ERROR_TEXT,
        ] {
            for bg in [
                bg::APP,
                bg::SIDEBAR,
                bg::CHROME,
                selection::SHOWN_TAB,
                bg::POPOVER,
            ] {
                let ratio = contrast_ratio(colour, bg);
                assert!(ratio >= 4.5, "#{colour:06X} on #{bg:06X} has contrast {ratio:.2}");
            }
        }
    }

    #[test]
    fn focused_tab_row_text_meets_contrast() {
        for colour in [text::PRIMARY, text::SECONDARY, text::MUTED, status::ERROR_TEXT] {
            let ratio = contrast_ratio(colour, selection::FOCUSED_TAB);
            assert!(
                ratio >= 4.5,
                "#{colour:06X} on the focused tab has contrast {ratio:.2}"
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
    fn contrast_ratio_extremes() {
        assert!((contrast_ratio(0xFFFFFF, 0x000000) - 21.0).abs() < 0.01);
        assert!((contrast_ratio(0x123456, 0x123456) - 1.0).abs() < 0.001);
    }
}
