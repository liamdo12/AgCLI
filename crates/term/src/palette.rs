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

/// The active theme's colour for slot `index` before any OSC 4/10/11 override.
pub fn default_color(index: usize) -> Rgb {
    default_color_in(&theme::palette(), index)
}

/// Every slot's default colour for one palette. Snapshots build this once per frame
/// instead of reading the shared palette for every cell.
pub fn default_table(p: &theme::Palette) -> [Rgb; COUNT] {
    std::array::from_fn(|i| default_color_in(p, i))
}

/// Slot `index` of palette `p`.
pub fn default_color_in(p: &theme::Palette, index: usize) -> Rgb {
    let ansi = &p.term_ansi;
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
        i if i == NamedColor::Foreground as usize => rgb(p.term_foreground),
        i if i == NamedColor::Background as usize => rgb(p.term_background),
        i if i == NamedColor::Cursor as usize => rgb(p.term_cursor),
        i if i == NamedColor::BrightForeground as usize => rgb(p.term_foreground),
        i if i == NamedColor::DimForeground as usize => dim(rgb(p.term_foreground), rgb(p.term_background)),
        i if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) => {
            let base = rgb(ansi[i - NamedColor::DimBlack as usize]);
            dim(base, rgb(p.term_background))
        }
        _ => rgb(p.term_foreground),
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
            theme::terminal::foreground()
        );
        assert_eq!(
            hex(default_color(NamedColor::Background as usize)),
            theme::terminal::background()
        );
        assert_eq!(hex(default_color_in(&theme::Palette::DARK, 4)), 0x7FB4FF);
        let table = default_table(&theme::Palette::LIGHT);
        assert_eq!(hex(table[4]), theme::Palette::LIGHT.term_ansi[4]);
    }
}
