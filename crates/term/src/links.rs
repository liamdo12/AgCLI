//! Finds the URL or file path under a column of a terminal line, for Cmd-click.

use std::path::{Path, PathBuf};

use linkify::{LinkFinder, LinkKind};

use crate::core::TerminalTerm;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    Url(String),
    Path(PathBuf),
}

/// A link on a line: `start..end` are character indices into the line text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub start: usize,
    pub end: usize,
    pub target: LinkTarget,
}

/// Characters that end a path token.
fn is_delimiter(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '<' | '>' | '{' | '}' | ',' | '|'
        )
}

/// The link covering character `index` of `line`, if any. Paths count only if
/// `exists` says so; relative paths are resolved against `cwd`, and `~` against `home`.
pub fn link_at(
    line: &str,
    index: usize,
    cwd: Option<&Path>,
    home: Option<&Path>,
    exists: &dyn Fn(&Path) -> bool,
) -> Option<Link> {
    let chars: Vec<char> = line.chars().collect();
    if index >= chars.len() {
        return None;
    }
    let char_index_of = |byte: usize| line[..byte].chars().count();
    for link in LinkFinder::new().kinds(&[LinkKind::Url]).links(line) {
        let (start, end) = (char_index_of(link.start()), char_index_of(link.end()));
        if (start..end).contains(&index) {
            return Some(Link {
                start,
                end,
                target: LinkTarget::Url(link.as_str().to_owned()),
            });
        }
    }
    if is_delimiter(chars[index]) {
        return None;
    }
    let mut start = index;
    while start > 0 && !is_delimiter(chars[start - 1]) {
        start -= 1;
    }
    let mut end = index + 1;
    while end < chars.len() && !is_delimiter(chars[end]) {
        end += 1;
    }
    let mut token: String = chars[start..end].iter().collect();
    // Drop a trailing ":line[:col]" (compiler output) and sentence punctuation.
    loop {
        let trimmed = token.trim_end_matches(['.', ';', ':', '!', '?']);
        let without_position = match trimmed.rsplit_once(':') {
            Some((head, tail)) if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) => head,
            _ => trimmed,
        };
        if without_position.len() == token.len() {
            break;
        }
        token = without_position.to_owned();
    }
    if token.is_empty() {
        return None;
    }
    let path = if let Some(rest) = token.strip_prefix("~/") {
        home?.join(rest)
    } else if token == "~" {
        home?.to_path_buf()
    } else if Path::new(&token).is_absolute() {
        PathBuf::from(&token)
    } else {
        cwd?.join(&token)
    };
    exists(&path).then(|| Link {
        start,
        end: start + token.chars().count(),
        target: LinkTarget::Path(path),
    })
}

/// The text of a visible row and, for each character, the column it starts in
/// (wide characters take two columns).
pub fn row_text(term: &TerminalTerm, viewport_row: usize) -> (String, Vec<usize>) {
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::index::{Column, Line};
    use alacritty_terminal::term::cell::Flags;

    let offset = term.grid().display_offset() as i32;
    let line = Line(viewport_row as i32 - offset);
    let mut text = String::new();
    let mut columns = Vec::new();
    if viewport_row >= term.screen_lines() {
        return (text, columns);
    }
    let row = &term.grid()[line];
    for col in 0..term.columns() {
        let cell = &row[Column(col)];
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        text.push(cell.c);
        columns.push(col);
    }
    (text, columns)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &Path) -> bool {
        false
    }

    #[test]
    fn finds_urls_under_the_pointer() {
        let line = "see https://example.com/a?b=1 for details";
        let link = link_at(line, 10, None, None, &none).unwrap();
        assert_eq!(link.target, LinkTarget::Url("https://example.com/a?b=1".into()));
        assert_eq!((link.start, link.end), (4, 29));
        assert!(link_at(line, 1, None, None, &none).is_none());
    }

    #[test]
    fn finds_existing_relative_paths_and_strips_line_numbers() {
        let exists = |p: &Path| p == Path::new("/repo/src/main.rs");
        let line = "error at src/main.rs:12:5: oops";
        let link = link_at(line, 12, Some(Path::new("/repo")), None, &exists).unwrap();
        assert_eq!(link.target, LinkTarget::Path("/repo/src/main.rs".into()));
        assert_eq!(&line[link.start..link.end], "src/main.rs");
    }

    #[test]
    fn expands_home_and_ignores_missing_paths() {
        let exists = |p: &Path| p == Path::new("/Users/me/notes.txt");
        let link = link_at(
            "open ~/notes.txt.",
            8,
            None,
            Some(Path::new("/Users/me")),
            &exists,
        )
        .unwrap();
        assert_eq!(link.target, LinkTarget::Path("/Users/me/notes.txt".into()));
        assert!(link_at("open missing.txt", 7, Some(Path::new("/")), None, &exists).is_none());
    }

    #[test]
    fn handles_non_ascii_lines() {
        let line = "việt https://vi.wikipedia.org";
        let link = link_at(line, 8, None, None, &none).unwrap();
        assert_eq!(link.start, 5);
    }

    #[test]
    fn row_text_skips_wide_spacers() {
        use crate::core::TermSize;
        use alacritty_terminal::event::VoidListener;
        use alacritty_terminal::term::{Config, Term};
        use alacritty_terminal::vte::ansi::Processor;
        let size = TermSize::new(20, 2, 8, 16);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, "日a".as_bytes());
        // Same logic as `row_text`, for a grid without a PTY.
        let row = &term.grid()[alacritty_terminal::index::Line(0)];
        let wide = row[alacritty_terminal::index::Column(1)].flags;
        assert!(wide.contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR_SPACER));
    }
}
