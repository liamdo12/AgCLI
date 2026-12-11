//! Scans PTY output for the OSC sequences `alacritty_terminal` ignores:
//! OSC 7 (working directory) and OSC 133 (shell prompt marks).

use std::path::PathBuf;

use alacritty_terminal::vte::{Parser, Perform};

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
}

/// A second, lightweight VTE parser that only collects OSC 7 and OSC 133.
pub struct OscScanner {
    parser: Parser,
    sink: Sink,
}

#[derive(Default)]
struct Sink(Vec<ShellEvent>);

impl Default for OscScanner {
    fn default() -> Self {
        Self {
            parser: Parser::new(),
            sink: Sink::default(),
        }
    }
}

impl OscScanner {
    /// Feeds bytes and returns the events completed by them (sequences may span calls).
    pub fn scan(&mut self, bytes: &[u8]) -> Vec<ShellEvent> {
        self.parser.advance(&mut self.sink, bytes);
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
    fn ignores_other_osc() {
        let mut s = OscScanner::default();
        assert!(s.scan(b"\x1b]0;title\x07\x1b]8;;http://x\x07").is_empty());
    }
}
