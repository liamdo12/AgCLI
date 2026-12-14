//! The last few lines of a tab's screen for its hover card. Reads only the visible rows
//! (never the scrollback) and never waits for the parser: if the grid is busy, the
//! caller keeps the lines it had.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color, NamedColor};

use crate::palette::{self, hex};

/// A run of same-coloured text on one preview line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewRun {
    pub text: String,
    pub fg: u32,
}

pub type PreviewLine = Vec<PreviewRun>;

/// The last `max_lines` non-empty visible rows, each cut to `max_cols` columns.
pub fn preview_lines<T: EventListener>(
    term: &Term<T>,
    max_lines: usize,
    max_cols: usize,
) -> Vec<PreviewLine> {
    let theme = theme::palette();
    let defaults = palette::default_table(&theme);
    let colors = term.colors();
    let resolve = |c: Color| -> u32 {
        let rgb = match c {
            Color::Spec(rgb) => rgb,
            Color::Indexed(i) => colors[i as usize].unwrap_or(defaults[i as usize]),
            Color::Named(n) => colors[n as usize].unwrap_or(defaults[n as usize]),
        };
        hex(rgb)
    };
    let grid = term.grid();
    let cols = term.columns().min(max_cols);
    let mut lines = Vec::new();
    for row in (0..term.screen_lines() as i32).rev() {
        let line = &grid[Line(row)];
        let mut runs: Vec<PreviewRun> = Vec::new();
        for col in 0..cols {
            let cell = &line[Column(col)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let fg = if cell.flags.contains(Flags::INVERSE) {
                resolve(cell.bg)
            } else if matches!(cell.fg, Color::Named(NamedColor::Foreground)) {
                theme.term_foreground
            } else {
                resolve(cell.fg)
            };
            let ch = if cell.c == '\t' { ' ' } else { cell.c };
            match runs.last_mut() {
                Some(run) if run.fg == fg => run.text.push(ch),
                _ => runs.push(PreviewRun {
                    text: ch.to_string(),
                    fg,
                }),
            }
        }
        // Drop trailing blanks; skip empty rows.
        while let Some(last) = runs.last_mut() {
            let trimmed = last.text.trim_end().len();
            if trimmed == 0 {
                runs.pop();
            } else {
                last.text.truncate(trimmed);
                break;
            }
        }
        if !runs.is_empty() {
            lines.push(runs);
            if lines.len() == max_lines {
                break;
            }
        }
    }
    lines.reverse();
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::TermSize;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    fn term_with(bytes: &[u8]) -> Term<VoidListener> {
        let size = TermSize::new(20, 6, 8, 16);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, bytes);
        term
    }

    fn text(line: &PreviewLine) -> String {
        line.iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn keeps_the_last_non_empty_rows_with_colours() {
        let term = term_with(b"one\r\n\r\ntwo\r\n\x1b[31mred\x1b[0m tail\r\nfour");
        let lines = preview_lines(&term, 3, 20);
        let texts: Vec<String> = lines.iter().map(text).collect();
        assert_eq!(texts, vec!["two", "red tail", "four"], "empty rows are skipped");
        assert_eq!(lines[1][0].text, "red");
        assert_eq!(lines[1][0].fg, theme::palette().term_ansi[1]);
    }

    #[test]
    fn lines_are_cut_to_width() {
        let term = term_with(b"abcdefghijklmnop");
        assert_eq!(text(&preview_lines(&term, 6, 5)[0]), "abcde");
    }
}
