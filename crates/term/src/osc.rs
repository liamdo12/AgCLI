//! Scans PTY output for the sequences `alacritty_terminal` ignores: OSC 7 (working
//! directory), OSC 133 (shell prompt marks), OSC 7501 (program status), OSC 9 / 777
//! (desktop notifications), and the XTVERSION and cell-size queries.

use std::path::PathBuf;

use alacritty_terminal::vte::{Params, Parser, Perform};

use crate::program_status::{self, Osc7501, ProgramReport};

/// Something the shell told us through an OSC sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    /// OSC 133;A: a prompt is about to be drawn.
    PromptStart,
    /// OSC 133;B: the prompt ended, the user is typing a command.
    InputStart,
    /// OSC 133;C: the command started running.
    CommandStart,
    /// OSC 133;D[;code]: the command finished.
    CommandFinished { exit_code: Option<i32> },
    /// OSC 7: the shell's working directory changed.
    Cwd(PathBuf),
    /// OSC 7501: a program reported its status.
    Program(ProgramReport),
    /// OSC 9 or OSC 777;notify: the program asked for a desktop notification.
    Notification { title: Option<String>, body: String },
    /// A query the reader answers itself, before the parser sees the same bytes.
    Query(Query),
}

/// Queries answered by the reader thread rather than `alacritty_terminal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    /// `OSC 7501 ; ?`
    ProgramStatus,
    /// `CSI > q` (XTVERSION)
    Version,
    /// `CSI 16 t` (cell size in pixels)
    CellSize,
}

/// A second, lightweight VTE parser that only collects the sequences above. Sequences
/// a program wrapped for tmux (`ESC P tmux; … ESC \`, inner ESCs doubled) are unwrapped
/// and scanned too, so notifications and links from inside tmux still arrive.
pub struct OscScanner {
    parser: Parser,
    sink: Sink,
    tmux: TmuxUnwrap,
    inner: Parser,
}

/// Splits raw bytes into the parts outside tmux passthrough wrappers and their
/// unwrapped content, in order.
#[derive(Default)]
struct TmuxUnwrap {
    /// Bytes of `ESC P tmux;` matched so far.
    matched: usize,
    inside: bool,
    /// The previous byte inside the wrapper was ESC.
    escape: bool,
    /// Unwrapped bytes of the current wrapper.
    content: Vec<u8>,
}

enum Segment {
    Outside(Vec<u8>),
    /// A complete wrapper's content.
    Inside(Vec<u8>),
}

const TMUX_PREFIX: &[u8] = b"\x1bPtmux;";
/// Longest wrapped content kept; anything longer is dropped (no real OSC is this big).
const TMUX_MAX: usize = 64 * 1024;

impl TmuxUnwrap {
    /// Feeds raw bytes. The prefix itself goes out with the outside bytes (it is
    /// harmless there: the outer parser just starts a DCS).
    fn feed(&mut self, bytes: &[u8]) -> Vec<Segment> {
        let mut segments = Vec::new();
        let mut outside = Vec::new();
        for &b in bytes {
            if self.inside {
                if self.escape {
                    self.escape = false;
                    match b {
                        // ESC ESC is an escaped ESC inside the wrapper.
                        0x1b => self.push(0x1b),
                        // ESC \ ends the wrapper; the outer parser gets the same ST so
                        // it leaves the DCS it started on the prefix.
                        b'\\' => {
                            self.inside = false;
                            segments.push(Segment::Inside(std::mem::take(&mut self.content)));
                            outside.extend_from_slice(b"\x1b\\");
                        }
                        _ => {
                            self.push(0x1b);
                            self.push(b);
                        }
                    }
                } else if b == 0x1b {
                    self.escape = true;
                } else {
                    self.push(b);
                }
                continue;
            }
            outside.push(b);
            if b == TMUX_PREFIX[self.matched] {
                self.matched += 1;
                if self.matched == TMUX_PREFIX.len() {
                    self.matched = 0;
                    self.inside = true;
                    segments.push(Segment::Outside(std::mem::take(&mut outside)));
                }
            } else {
                self.matched = usize::from(b == TMUX_PREFIX[0]);
            }
        }
        if !outside.is_empty() {
            segments.push(Segment::Outside(outside));
        }
        segments
    }

    fn push(&mut self, b: u8) {
        if self.content.len() < TMUX_MAX {
            self.content.push(b);
        }
    }
}

#[derive(Default)]
struct Sink(Vec<ShellEvent>, usize);

impl Default for OscScanner {
    fn default() -> Self {
        Self {
            parser: Parser::new(),
            sink: Sink::default(),
            tmux: TmuxUnwrap::default(),
            inner: Parser::new(),
        }
    }
}

impl OscScanner {
    /// How many times a program pushed kitty keyboard flags (`CSI > … u`) since the last
    /// call.
    pub fn take_keyboard_pushes(&mut self) -> usize {
        std::mem::take(&mut self.sink.1)
    }

    /// Feeds bytes and returns the events completed by them (sequences may span calls).
    pub fn scan(&mut self, bytes: &[u8]) -> Vec<ShellEvent> {
        // Fast path: no wrapper in progress and none can start in these bytes.
        if !self.tmux.inside && self.tmux.matched == 0 && !bytes.contains(&0x1b) {
            self.parser.advance(&mut self.sink, bytes);
            return std::mem::take(&mut self.sink.0);
        }
        for segment in self.tmux.feed(bytes) {
            match segment {
                Segment::Outside(b) => self.parser.advance(&mut self.sink, &b),
                Segment::Inside(b) => self.inner.advance(&mut self.sink, &b),
            }
        }
        std::mem::take(&mut self.sink.0)
    }
}

impl Perform for Sink {
    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        let Some(kind) = params.first() else { return };
        match *kind {
            b"7" => {
                // The URL may itself contain ';', which vte splits on.
                let url = params[1..].join(&b';');
                if let Some(path) = parse_osc7(&url) {
                    self.0.push(ShellEvent::Cwd(path));
                }
            }
            b"7501" => match program_status::parse(&params[1..].join(&b';')) {
                Some(Osc7501::Query) => self.0.push(ShellEvent::Query(Query::ProgramStatus)),
                Some(Osc7501::Report(report)) => self.0.push(ShellEvent::Program(report)),
                None => {}
            },
            b"9" => {
                let body = params[1..].join(&b';');
                // OSC 9;4 is a progress bar (ConEmu), not a notification.
                if body.starts_with(b"4;") || body == b"4" {
                    return;
                }
                if let Some(body) = notification_text(&body) {
                    self.0.push(ShellEvent::Notification { title: None, body });
                }
            }
            b"777" if params.get(1).copied() == Some(b"notify") => {
                let title = params.get(2).and_then(|t| notification_text(t));
                let body = params.get(3..).map(|b| b.join(&b';')).unwrap_or_default();
                let body = notification_text(&body).unwrap_or_default();
                if title.is_some() || !body.is_empty() {
                    self.0.push(ShellEvent::Notification { title, body });
                }
            }
            b"133" => {
                let event = match params.get(1).copied() {
                    Some(b"A") => ShellEvent::PromptStart,
                    Some(b"B") => ShellEvent::InputStart,
                    Some(b"C") => ShellEvent::CommandStart,
                    Some(b"D") => ShellEvent::CommandFinished {
                        exit_code: params
                            .get(2)
                            .and_then(|p| std::str::from_utf8(p).ok())
                            .and_then(|s| s.trim().parse().ok()),
                    },
                    _ => return,
                };
                self.0.push(event);
            }
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], _ignore: bool, action: char) {
        let first = params.iter().next().and_then(|p| p.first().copied()).unwrap_or(0);
        match (action, intermediates) {
            ('q', [b'>']) if first == 0 => self.0.push(ShellEvent::Query(Query::Version)),
            ('u', [b'>']) => self.1 += 1,
            ('t', []) if first == 16 => self.0.push(ShellEvent::Query(Query::CellSize)),
            _ => {}
        }
    }
}

/// Notification text: UTF-8, control characters removed, at most 512 characters.
fn notification_text(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let clean: String = text.chars().filter(|c| !c.is_control()).take(512).collect();
    let clean = clean.trim().to_owned();
    (!clean.is_empty()).then_some(clean)
}

/// Parses `file://host/percent%20encoded/path` into a path. The host is ignored
/// (a different host means a remote shell; we still show its path).
pub fn parse_osc7(url: &[u8]) -> Option<PathBuf> {
    let rest = url.strip_prefix(b"file://")?;
    let path_start = rest.iter().position(|&b| b == b'/')?;
    let decoded = percent_decode(&rest[path_start..])?;
    Some(PathBuf::from(String::from_utf8(decoded).ok()?))
}

fn percent_decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%' {
            let hex = input.get(i + 1..i + 3)?;
            let value = u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
            out.push(value);
            i += 3;
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_prompt_marks_with_exit_code() {
        let mut s = OscScanner::default();
        let events = s.scan(b"\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07out\x1b]133;D;2\x1b\\");
        assert_eq!(
            events,
            vec![
                ShellEvent::PromptStart,
                ShellEvent::InputStart,
                ShellEvent::CommandStart,
                ShellEvent::CommandFinished { exit_code: Some(2) },
            ]
        );
    }

    #[test]
    fn finished_without_code_is_none() {
        let mut s = OscScanner::default();
        assert_eq!(
            s.scan(b"\x1b]133;D\x07"),
            vec![ShellEvent::CommandFinished { exit_code: None }]
        );
    }

    #[test]
    fn sequence_split_across_reads() {
        let mut s = OscScanner::default();
        assert!(s.scan(b"\x1b]7;file://mac/Us").is_empty());
        assert_eq!(s.scan(b"ers/me\x07"), vec![ShellEvent::Cwd("/Users/me".into())]);
    }

    #[test]
    fn osc7_decodes_percent_escapes_and_semicolons() {
        assert_eq!(
            parse_osc7(b"file://host/tmp/a%20b/c%C3%A9"),
            Some("/tmp/a b/cé".into())
        );
        let mut s = OscScanner::default();
        assert_eq!(
            s.scan(b"\x1b]7;file://h/x;y\x07"),
            vec![ShellEvent::Cwd("/x;y".into())]
        );
        assert_eq!(parse_osc7(b"http://host/tmp"), None);
        assert_eq!(parse_osc7(b"file://host/bad%zz"), None);
    }

    #[test]
    fn program_status_reports_and_query() {
        let mut s = OscScanner::default();
        let events =
            s.scan(b"\x1b]7501;?\x07\x1b[c\x1b]7501;state=blocked:app=claude-code:kind=permission\x07");
        assert_eq!(events[0], ShellEvent::Query(Query::ProgramStatus));
        match &events[1] {
            ShellEvent::Program(r) => {
                assert_eq!(r.state, program_status::ProgramState::Blocked);
                assert_eq!(r.app.as_deref(), Some("claude-code"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(events.len(), 2);
        // Malformed reports are dropped.
        assert!(s.scan(b"\x1b]7501;state=nope\x07").is_empty());
    }

    #[test]
    fn notifications() {
        let mut s = OscScanner::default();
        assert_eq!(
            s.scan(b"\x1b]9;Build finished; 3 warnings\x07"),
            vec![ShellEvent::Notification {
                title: None,
                body: "Build finished; 3 warnings".into()
            }]
        );
        assert!(
            s.scan(b"\x1b]9;4;1;50\x07").is_empty(),
            "progress, not a notification"
        );
        assert_eq!(
            s.scan(b"\x1b]777;notify;Claude;Needs you\x1b\\"),
            vec![ShellEvent::Notification {
                title: Some("Claude".into()),
                body: "Needs you".into()
            }]
        );
        assert!(s.scan(b"\x1b]9;\x07").is_empty());
    }

    #[test]
    fn version_and_cell_size_queries() {
        let mut s = OscScanner::default();
        assert_eq!(
            s.scan(b"\x1b[>0q\x1b[>q\x1b[16t\x1b[14t\x1b[?u"),
            vec![
                ShellEvent::Query(Query::Version),
                ShellEvent::Query(Query::Version),
                ShellEvent::Query(Query::CellSize),
            ]
        );
    }

    #[test]
    fn unwraps_tmux_passthrough() {
        let mut s = OscScanner::default();
        // OSC 9 wrapped by a program inside tmux, split across two reads.
        assert!(s.scan(b"\x1bPtmux;\x1b\x1b]9;from ").is_empty());
        assert_eq!(
            s.scan(b"tmux\x07\x1b\\after"),
            vec![ShellEvent::Notification {
                title: None,
                body: "from tmux".into()
            }]
        );
        // Two wrapped notifications in a row both arrive.
        assert_eq!(
            s.scan(b"\x1bPtmux;\x1b\x1b]9;one\x07\x1b\\\x1bPtmux;\x1b\x1b]9;one\x07\x1b\\")
                .len(),
            2
        );
        // Ordinary output and unrelated DCS are untouched.
        assert!(s.scan(b"\x1bPq#0;2;0;0;0\x1b\\").is_empty());
        assert_eq!(
            s.scan(b"\x1b]9;plain\x07"),
            vec![ShellEvent::Notification {
                title: None,
                body: "plain".into()
            }]
        );
    }

    #[test]
    fn ignores_other_osc() {
        let mut s = OscScanner::default();
        assert!(s.scan(b"\x1b]0;title\x07\x1b]8;;http://x\x07").is_empty());
    }
}
