//! Draws common box-drawing and block characters as rectangles so that lines and
//! blocks join without gaps between rows, whatever the font's metrics. Characters not
//! covered here (double lines, diagonals…) fall back to the font.

use gpui::{Bounds, Pixels, point, px, size};

/// A rectangle to fill with the cell's foreground colour at `alpha` opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxRect {
    pub bounds: Bounds<Pixels>,
    pub alpha: f32,
}

/// Line weight on each side of the cell centre: 0 none, 1 light, 2 heavy.
#[derive(Clone, Copy)]
struct Arms {
    left: u8,
    right: u8,
    up: u8,
    down: u8,
}

const fn arms(left: u8, right: u8, up: u8, down: u8) -> Option<Arms> {
    Some(Arms {
        left,
        right,
        up,
        down,
    })
}

fn line_arms(c: char) -> Option<Arms> {
    match c {
        '─' => arms(1, 1, 0, 0),
        '━' => arms(2, 2, 0, 0),
        '│' => arms(0, 0, 1, 1),
        '┃' => arms(0, 0, 2, 2),
        '┌' | '╭' => arms(0, 1, 0, 1),
        '┐' | '╮' => arms(1, 0, 0, 1),
        '└' | '╰' => arms(0, 1, 1, 0),
        '┘' | '╯' => arms(1, 0, 1, 0),
        '┏' => arms(0, 2, 0, 2),
        '┓' => arms(2, 0, 0, 2),
        '┗' => arms(0, 2, 2, 0),
        '┛' => arms(2, 0, 2, 0),
        '├' => arms(0, 1, 1, 1),
        '┤' => arms(1, 0, 1, 1),
        '┬' => arms(1, 1, 0, 1),
        '┴' => arms(1, 1, 1, 0),
        '┼' => arms(1, 1, 1, 1),
        '┣' => arms(0, 2, 2, 2),
        '┫' => arms(2, 0, 2, 2),
        '┳' => arms(2, 2, 0, 2),
        '┻' => arms(2, 2, 2, 0),
        '╋' => arms(2, 2, 2, 2),
        '╴' => arms(1, 0, 0, 0),
        '╵' => arms(0, 0, 1, 0),
        '╶' => arms(0, 1, 0, 0),
        '╷' => arms(0, 0, 0, 1),
        _ => None,
    }
}

/// Rectangles for `c` drawn in `cell`, or `None` to let the font draw it.
pub fn rects(c: char, cell: Bounds<Pixels>) -> Option<Vec<BoxRect>> {
    if let Some(a) = line_arms(c) {
        return Some(line_rects(a, cell));
    }
    block_rects(c, cell)
}

fn line_rects(a: Arms, cell: Bounds<Pixels>) -> Vec<BoxRect> {
    let w = f32::from(cell.size.width);
    let h = f32::from(cell.size.height);
    let x0 = f32::from(cell.origin.x);
    let y0 = f32::from(cell.origin.y);
    let light = (w / 8.0).round().max(1.0);
    let thickness = |weight: u8| if weight == 2 { light * 2.0 } else { light };
    // Snap the centre so lines in neighbouring cells line up exactly.
    let cx = (x0 + w / 2.0).floor();
    let cy = (y0 + h / 2.0).floor();
    let mut out = Vec::with_capacity(4);
    let mut push = |x: f32, y: f32, width: f32, height: f32| {
        out.push(BoxRect {
            bounds: Bounds::new(point(px(x), px(y)), size(px(width), px(height))),
            alpha: 1.0,
        });
    };
    // Horizontal arms extend past the centre by half the vertical line's thickness
    // (and vice versa) so corners are filled.
    let vt = thickness(a.up.max(a.down));
    let ht = thickness(a.left.max(a.right));
    if a.left > 0 {
        let t = thickness(a.left);
        push(x0, cy - (t / 2.0).floor(), cx - x0 + (vt / 2.0).ceil(), t);
    }
    if a.right > 0 {
        let t = thickness(a.right);
        let start = cx - (vt / 2.0).floor();
        push(start, cy - (t / 2.0).floor(), x0 + w - start, t);
    }
    if a.up > 0 {
        let t = thickness(a.up);
        push(cx - (t / 2.0).floor(), y0, t, cy - y0 + (ht / 2.0).ceil());
    }
    if a.down > 0 {
        let t = thickness(a.down);
        let start = cy - (ht / 2.0).floor();
        push(cx - (t / 2.0).floor(), start, t, y0 + h - start);
    }
    out
}

fn block_rects(c: char, cell: Bounds<Pixels>) -> Option<Vec<BoxRect>> {
    let w = cell.size.width;
    let h = cell.size.height;
    let o = cell.origin;
    let rect = |x: Pixels, y: Pixels, width: Pixels, height: Pixels, alpha: f32| BoxRect {
        bounds: Bounds::new(point(o.x + x, o.y + y), size(width, height)),
        alpha,
    };
    let full = |alpha: f32| vec![rect(px(0.), px(0.), w, h, alpha)];
    let code = c as u32;
    let out = match c {
        '█' => full(1.0),
        '░' => full(0.25),
        '▒' => full(0.5),
        '▓' => full(0.75),
        '▀' => vec![rect(px(0.), px(0.), w, h / 2.0, 1.0)],
        '▐' => vec![rect(w / 2.0, px(0.), w / 2.0, h, 1.0)],
        '▔' => vec![rect(px(0.), px(0.), w, h / 8.0, 1.0)],
        '▕' => vec![rect(w * 7.0 / 8.0, px(0.), w / 8.0, h, 1.0)],
        // ▁▂▃▄▅▆▇: lower n/8 blocks.
        _ if (0x2581..=0x2587).contains(&code) => {
            let eighths = (code - 0x2580) as f32;
            let height = h * eighths / 8.0;
            vec![rect(px(0.), h - height, w, height, 1.0)]
        }
        // ▉▊▋▌▍▎▏: left n/8 blocks (7/8 down to 1/8).
        _ if (0x2589..=0x258F).contains(&code) => {
            let eighths = (0x2590 - code) as f32;
            vec![rect(px(0.), px(0.), w * eighths / 8.0, h, 1.0)]
        }
        _ => return None,
    };
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell() -> Bounds<Pixels> {
        Bounds::new(point(px(16.), px(40.)), size(px(8.), px(20.)))
    }

    #[test]
    fn vertical_line_spans_full_cell_height() {
        let r = rects('│', cell()).unwrap();
        let top = r
            .iter()
            .map(|r| f32::from(r.bounds.origin.y))
            .fold(f32::MAX, f32::min);
        let bottom = r
            .iter()
            .map(|r| f32::from(r.bounds.origin.y + r.bounds.size.height))
            .fold(0.0, f32::max);
        assert_eq!((top, bottom), (40.0, 60.0));
    }

    #[test]
    fn horizontal_line_spans_full_cell_width() {
        let r = rects('─', cell()).unwrap();
        let left = r
            .iter()
            .map(|r| f32::from(r.bounds.origin.x))
            .fold(f32::MAX, f32::min);
        let right = r
            .iter()
            .map(|r| f32::from(r.bounds.origin.x + r.bounds.size.width))
            .fold(0.0, f32::max);
        assert_eq!((left, right), (16.0, 24.0));
    }

    #[test]
    fn blocks_and_shades() {
        assert_eq!(rects('█', cell()).unwrap()[0].bounds, cell());
        assert_eq!(rects('▒', cell()).unwrap()[0].alpha, 0.5);
        let lower_half = rects('▄', cell()).unwrap()[0].bounds;
        assert_eq!(f32::from(lower_half.size.height), 10.0);
        assert_eq!(f32::from(lower_half.origin.y), 50.0);
        let left_half = rects('▌', cell()).unwrap()[0].bounds;
        assert_eq!(f32::from(left_half.size.width), 4.0);
    }

    #[test]
    fn other_characters_use_the_font() {
        assert!(rects('a', cell()).is_none());
        assert!(rects('═', cell()).is_none());
    }
}
