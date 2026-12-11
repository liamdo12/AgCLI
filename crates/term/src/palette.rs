//! Default terminal colours for all 256 indexed colours plus the named slots
//! (foreground, background, cursor, dim and bright variants).

use alacritty_terminal::vte::ansi::{NamedColor, Rgb};

/// Number of colour slots `alacritty_terminal` tracks (256 indexed + named).
pub const COUNT: usize = 269;

pub fn rgb(hex: u32) -> Rgb {
    Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}

pub fn hex(c: Rgb) -> u32 {
    (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b)
}

/// The theme's colour for slot `index` before any OSC 4/10/11 override.
pub fn default_color(index: usize) -> Rgb {
    let ansi = &theme::terminal::ANSI;
    match index {
        0..=15 => rgb(ansi[index]),
        16..=231 => {
            let i = index - 16;
            let level = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
            Rgb {
                r: level(i / 36),
                g: level((i / 6) % 6),
                b: level(i % 6),
            }
        }
        232..=255 => {
            let v = (8 + (index - 232) * 10) as u8;
            Rgb { r: v, g: v, b: v }
        }
        i if i == NamedColor::Foreground as usize => rgb(theme::terminal::FOREGROUND),
        i if i == NamedColor::Background as usize => rgb(theme::terminal::BACKGROUND),
        i if i == NamedColor::Cursor as usize => rgb(theme::terminal::CURSOR),
        i if i == NamedColor::BrightForeground as usize => rgb(theme::terminal::FOREGROUND),
        i if i == NamedColor::DimForeground as usize => {
            dim(rgb(theme::terminal::FOREGROUND), rgb(theme::terminal::BACKGROUND))
        }
        i if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) => {
            let base = rgb(ansi[i - NamedColor::DimBlack as usize]);
            dim(base, rgb(theme::terminal::BACKGROUND))
        }
        _ => rgb(theme::terminal::FOREGROUND),
    }
}

/// Mixes a colour two thirds of the way towards the background (SGR 2 "dim").
pub fn dim(fg: Rgb, bg: Rgb) -> Rgb {
    let mix = |a: u8, b: u8| ((u16::from(a) * 2 + u16::from(b)) / 3) as u8;
    Rgb {
        r: mix(fg.r, bg.r),
        g: mix(fg.g, bg.g),
        b: mix(fg.b, bg.b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_and_grey_ramp_match_xterm() {
        assert_eq!(hex(default_color(16)), 0x000000);
        assert_eq!(hex(default_color(196)), 0xFF0000);
        assert_eq!(hex(default_color(231)), 0xFFFFFF);
        assert_eq!(hex(default_color(232)), 0x080808);
        assert_eq!(hex(default_color(255)), 0xEEEEEE);
    }

    #[test]
    fn named_slots_use_theme() {
        assert_eq!(
            hex(default_color(NamedColor::Foreground as usize)),
            theme::terminal::FOREGROUND
        );
        assert_eq!(
            hex(default_color(NamedColor::Background as usize)),
            theme::terminal::BACKGROUND
        );
        assert_eq!(hex(default_color(4)), 0x7FB4FF);
    }
}
