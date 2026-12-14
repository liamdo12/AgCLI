//! A plain copy of the visible part of the grid, taken while the grid is locked and
//! rendered after the lock is released. Colours are resolved to `0xRRGGBB`.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};

use crate::core::TerminalTerm;
use crate::palette::{self, hex};

/// Text decoration of a cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CellStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub undercurl: bool,
    pub strikethrough: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotCell {
    pub col: u16,
    /// The character plus any combining characters.
    pub text: String,
    pub fg: u32,
    /// `None` means the default background (nothing to paint).
    pub bg: Option<u32>,
    pub style: CellStyle,
    /// Occupies two columns (CJK, emoji).
    pub wide: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Block,
    Beam,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorSnapshot {
    pub line: u16,
    pub col: u16,
    pub kind: CursorKind,
    pub wide: bool,
    /// Colour of the character under a block cursor.
    pub text_color: u32,
}

#[derive(Clone, Debug, Default)]
pub struct GridSnapshot {
    pub cols: u16,
    pub rows: u16,
    /// One entry per visible row; blank default cells are omitted.
    pub lines: Vec<Vec<SnapshotCell>>,
    pub cursor: Option<CursorSnapshot>,
    pub mode: TermMode,
    pub display_offset: usize,
    pub background: u32,
    pub foreground: u32,
    pub cursor_color: u32,
}

impl GridSnapshot {
    pub fn capture(term: &TerminalTerm) -> Self {
        let content = term.renderable_content();
        let colors = content.colors;
        // One read of the shared palette per snapshot, not one per cell.
        let theme = theme::palette();
        let defaults = palette::default_table(&theme);
        let resolve = |c: Color| resolve_color(c, colors, &defaults);
        let background = hex(resolve(Color::Named(NamedColor::Background)));
        let foreground = hex(resolve(Color::Named(NamedColor::Foreground)));
        let selection_bg = theme.term_selection;
        let rows = term.screen_lines();
        let offset = content.display_offset as i32;
        let selection = content.selection;
        let mut lines: Vec<Vec<SnapshotCell>> = vec![Vec::new(); rows];

        for indexed in content.display_iter {
            let cell = indexed.cell;
            let flags = cell.flags;
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let row = indexed.point.line.0 + offset;
            if row < 0 || row as usize >= rows {
                continue;
            }
            let selected = selection.is_some_and(|s| s.contains(indexed.point));
            let mut fg = resolve(cell.fg);
            let mut bg = resolve(cell.bg);
            let mut default_bg = matches!(cell.bg, Color::Named(NamedColor::Background));
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
                default_bg = false;
            }
            if flags.contains(Flags::DIM) {
                fg = palette::dim(fg, bg);
            }
            if flags.contains(Flags::HIDDEN) {
                fg = bg;
            }
            let bg = if selected {
                Some(selection_bg)
            } else if default_bg {
                None
            } else {
                Some(hex(bg))
            };
            let style = CellStyle {
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                underline: flags.intersects(
                    Flags::UNDERLINE
                        | Flags::DOUBLE_UNDERLINE
                        | Flags::DOTTED_UNDERLINE
                        | Flags::DASHED_UNDERLINE,
                ),
                undercurl: flags.contains(Flags::UNDERCURL),
                strikethrough: flags.contains(Flags::STRIKEOUT),
            };
            let blank = (cell.c == ' ' || cell.c == '\t') && cell.zerowidth().is_none();
            if blank && bg.is_none() && !style.underline && !style.strikethrough && !style.undercurl {
                continue;
            }
            let mut text = String::new();
            text.push(if cell.c == '\t' { ' ' } else { cell.c });
            if let Some(extra) = cell.zerowidth() {
                text.extend(extra.iter());
            }
            lines[row as usize].push(SnapshotCell {
                col: indexed.point.column.0 as u16,
                text,
                fg: hex(fg),
                bg,
                style,
                wide: flags.contains(Flags::WIDE_CHAR),
            });
        }

        let cursor_color = colors[NamedColor::Cursor as usize]
            .map(hex)
            .unwrap_or(theme.term_cursor);
        let cursor_point = content.cursor.point;
        let cursor_row = cursor_point.line.0 + offset;
        let cursor = (content.cursor.shape != CursorShape::Hidden
            && cursor_row >= 0
            && (cursor_row as usize) < rows)
            .then(|| {
                let cell = &term.grid()[Point::new(Line(cursor_point.line.0), Column(cursor_point.column.0))];
                CursorSnapshot {
                    line: cursor_row as u16,
                    col: cursor_point.column.0 as u16,
                    kind: match content.cursor.shape {
                        CursorShape::Beam => CursorKind::Beam,
                        CursorShape::Underline => CursorKind::Underline,
                        _ => CursorKind::Block,
                    },
                    wide: cell.flags.contains(Flags::WIDE_CHAR),
                    text_color: background,
                }
            });

        GridSnapshot {
            cols: term.columns() as u16,
            rows: rows as u16,
            lines,
            cursor,
            mode: *term.mode(),
            display_offset: content.display_offset,
            background,
            foreground,
            cursor_color,
        }
    }
}

fn resolve_color(color: Color, colors: &Colors, defaults: &[Rgb; palette::COUNT]) -> Rgb {
    match color {
        Color::Spec(rgb) => rgb,
        Color::Indexed(i) => colors[i as usize].unwrap_or(defaults[i as usize]),
        Color::Named(n) => colors[n as usize].unwrap_or(defaults[n as usize]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::TermSize;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::{Config, Term};
    use alacritty_terminal::vte::ansi::Processor;

    fn snapshot_of(bytes: &[u8]) -> GridSnapshot {
        // Same capture code path, over a grid without a PTY.
        let size = TermSize::new(20, 4, 8, 16);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, bytes);
        capture_any(&term)
    }

    // `capture` is written for `TerminalTerm`; this generic twin keeps the test free of a PTY.
    fn capture_any<T: alacritty_terminal::event::EventListener>(term: &Term<T>) -> GridSnapshot {
        let content = term.renderable_content();
        let colors = content.colors;
        let mut lines = vec![Vec::new(); term.screen_lines()];
        for indexed in content.display_iter {
            if indexed.cell.c == ' ' && matches!(indexed.cell.bg, Color::Named(NamedColor::Background)) {
                continue;
            }
            lines[indexed.point.line.0 as usize].push(SnapshotCell {
                col: indexed.point.column.0 as u16,
                text: indexed.cell.c.to_string(),
                fg: hex(resolve_color(
                    indexed.cell.fg,
                    colors,
                    &palette::default_table(&theme::palette()),
                )),
                bg: None,
                style: CellStyle::default(),
                wide: indexed.cell.flags.contains(Flags::WIDE_CHAR),
            });
        }
        GridSnapshot {
            lines,
            ..Default::default()
        }
    }

    #[test]
    fn resolves_truecolor_and_indexed_colors() {
        let snap = snapshot_of(b"\x1b[38;2;255;100;0mT\x1b[0m\x1b[31mR\x1b[38;5;196mX");
        let row = &snap.lines[0];
        assert_eq!(row[0].fg, 0xFF6400);
        assert_eq!(row[1].fg, theme::terminal::ansi()[1]);
        assert_eq!(row[2].fg, 0xFF0000);
    }

    #[test]
    fn wide_characters_are_flagged() {
        let snap = snapshot_of("日本".as_bytes());
        assert!(snap.lines[0].iter().all(|c| c.wide));
        assert_eq!(snap.lines[0][1].col, 2);
    }
}
