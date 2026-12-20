//! OSC 7501 (Program Status Protocol, rev 0.4): programs such as Claude Code report
//! whether they are working, waiting on the user, or done.
//!
//! Wire format: `ESC ] 7501 ; key=value[:key=value]... ST`. A report that breaks any
//! limit is ignored whole. The query `ESC ] 7501 ; ? ST` is answered with
//! [`QUERY_REPLY`]; programs send DA1 right after it, so the reply must reach the PTY
//! before the parser answers that DA1.

use std::collections::HashMap;

/// Our answer to `OSC 7501 ; ?`, listing every state and kind we understand.
pub const QUERY_REPLY: &[u8] =
    b"\x1b]7501;?:states=idle,working,done,blocked,error,clear:kinds=permission,question,auth\x1b\\";

/// The longest sequence body we accept (the spec's cap is 4096 bytes for the whole
/// sequence; the body is what follows `7501;`).
const MAX_BODY: usize = 4096;
const MAX_TITLE_ENCODED: usize = 256;
const MAX_MSG_ENCODED: usize = 2732;
const MAX_RECORDS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProgramState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
    /// Removes the record.
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockedKind {
    Permission,
    Question,
    Auth,
}

/// One parsed report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramReport {
    pub state: ProgramState,
    pub kind: Option<BlockedKind>,
    /// 0–100; `None` means indeterminate.
    pub progress: Option<u8>,
    pub app: Option<String>,
    /// Slash path; `None` is the root record.
    pub id: Option<String>,
    pub title: Option<String>,
    pub msg: Option<String>,
}

/// What an OSC 7501 sequence asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Osc7501 {
    Query,
    Report(ProgramReport),
}

/// Parses the body of an OSC 7501 sequence (everything after `7501;`). Returns `None`
/// for anything malformed or over a limit.
pub fn parse(body: &[u8]) -> Option<Osc7501> {
    if body.len() > MAX_BODY {
        return None;
    }
    if body == b"?" || body.starts_with(b"?:") {
        return Some(Osc7501::Query);
    }
    let text = std::str::from_utf8(body).ok()?;
    let mut state = None;
    let mut kind = None;
    let mut progress = None;
    let mut app = None;
    let mut id = None;
    let mut title = None;
    let mut msg = None;
    for pair in text.split(':') {
        let (key, value) = pair.split_once('=')?;
        if key.is_empty() || key.len() > 16 || !key.bytes().all(|b| b.is_ascii_lowercase()) {
            return None;
        }
        if !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.,+/=-".contains(&b))
        {
            return None;
        }
        match key {
            "state" => {
                state = Some(match value {
                    "idle" => ProgramState::Idle,
                    "working" => ProgramState::Working,
                    "done" => ProgramState::Done,
                    "blocked" => ProgramState::Blocked,
                    "error" => ProgramState::Error,
                    "clear" => ProgramState::Clear,
                    _ => return None,
                })
            }
            "kind" => {
                kind = Some(match value {
                    "permission" => BlockedKind::Permission,
                    "question" => BlockedKind::Question,
                    "auth" => BlockedKind::Auth,
                    _ => return None,
                })
            }
            "progress" => {
                let p: u8 = value.parse().ok()?;
                if p > 100 {
                    return None;
                }
                progress = Some(p);
            }
            "app" => {
                let ok = (1..=32).contains(&value.len())
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b));
                if !ok {
                    return None;
                }
                app = Some(value.to_string());
            }
            "id" => {
                if !valid_id(value) {
                    return None;
                }
                id = Some(value.to_string());
            }
            "title" => {
                if value.len() > MAX_TITLE_ENCODED {
                    return None;
                }
                title = Some(decode_text(value)?);
            }
            "msg" => {
                if value.len() > MAX_MSG_ENCODED {
                    return None;
                }
                msg = Some(decode_text(value)?);
            }
            // Unknown keys are allowed so newer programs keep working.
            _ => {}
        }
    }
    let state = state?;
    if kind.is_some() && state != ProgramState::Blocked {
        kind = None;
    }
    if !matches!(state, ProgramState::Working | ProgramState::Blocked) {
        progress = None;
    }
    Some(Osc7501::Report(ProgramReport {
        state,
        kind,
        progress,
        app,
        id,
        title,
        msg,
    }))
}

fn valid_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 128 {
        return false;
    }
    let segments: Vec<&str> = id.split('/').collect();
    segments.len() <= 8 && segments.iter().all(|s| !s.is_empty() && s.len() <= 32)
}

/// Decodes base64 UTF-8 text without control characters.
fn decode_text(value: &str) -> Option<String> {
    let bytes = decode_base64(value)?;
    let text = String::from_utf8(bytes).ok()?;
    if text.chars().any(char::is_control) {
        return None;
    }
    Some(text)
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let input = input.trim_end_matches('=');
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for b in input.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    // A single leftover symbol (6 bits) can't encode a byte.
    if bits >= 6 {
        return None;
    }
    Some(out)
}

/// The records a tab holds, keyed by report id, least recently updated evicted first.
#[derive(Clone, Debug, Default)]
pub struct ProgramRecords {
    records: HashMap<Option<String>, (u64, ProgramReport)>,
    clock: u64,
}

impl ProgramRecords {
    /// Applies a report. Returns true if the records changed.
    pub fn apply(&mut self, report: ProgramReport) -> bool {
        if report.state == ProgramState::Clear {
            return self.records.remove(&report.id).is_some();
        }
        self.clock += 1;
        if !self.records.contains_key(&report.id)
            && self.records.len() >= MAX_RECORDS
            && let Some(oldest) = self
                .records
                .iter()
                .min_by_key(|(_, (t, _))| *t)
                .map(|(k, _)| k.clone())
        {
            self.records.remove(&oldest);
        }
        let changed = self.records.get(&report.id).map(|(_, r)| r) != Some(&report);
        self.records.insert(report.id.clone(), (self.clock, report));
        changed
    }

    /// The program exited or a new prompt started (OSC 133;A): `working` and `blocked`
    /// records end; `done`, `error` and `idle` stay. Returns true if anything changed.
    pub fn end_of_program(&mut self) -> bool {
        let before = self.records.len();
        self.records
            .retain(|_, (_, r)| !matches!(r.state, ProgramState::Working | ProgramState::Blocked));
        self.records.len() != before
    }

    /// RIS (full reset) clears everything.
    pub fn clear(&mut self) -> bool {
        let had = !self.records.is_empty();
        self.records.clear();
        had
    }

    /// The record to show for the tab: highest priority, newest among equals.
    pub fn top(&self) -> Option<&ProgramReport> {
        self.records
            .values()
            .max_by_key(|(t, r)| (priority(r.state), *t))
            .map(|(_, r)| r)
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

/// Display priority: blocked > error > working > done > idle. Working outranks done so
/// a finished subtask never hides a running one.
pub fn priority(state: ProgramState) -> u8 {
    match state {
        ProgramState::Blocked => 5,
        ProgramState::Error => 4,
        ProgramState::Working => 3,
        ProgramState::Done => 2,
        ProgramState::Idle => 1,
        ProgramState::Clear => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(body: &str) -> ProgramReport {
        match parse(body.as_bytes()) {
            Some(Osc7501::Report(r)) => r,
            other => panic!("{body}: {other:?}"),
        }
    }

    #[test]
    fn parses_what_claude_code_sends() {
        // Captured from Claude Code 2.1.345.
        let r = report("state=working:app=claude-code:msg=V3JpdGluZyBoZWxsby50eHQ=");
        assert_eq!(r.state, ProgramState::Working);
        assert_eq!(r.app.as_deref(), Some("claude-code"));
        assert_eq!(r.msg.as_deref(), Some("Writing hello.txt"));
        assert_eq!(report("state=done:app=claude-code").state, ProgramState::Done);
        assert_eq!(report("state=idle:app=claude-code").state, ProgramState::Idle);
    }

    #[test]
    fn parses_blocked_kind_progress_id_title() {
        let r = report("state=blocked:kind=permission:progress=40:id=a/b:title=SGk=");
        assert_eq!(r.kind, Some(BlockedKind::Permission));
        assert_eq!(r.progress, Some(40));
        assert_eq!(r.id.as_deref(), Some("a/b"));
        assert_eq!(r.title.as_deref(), Some("Hi"));
        // kind only with blocked; progress only with working/blocked
        let r = report("state=done:kind=question:progress=10");
        assert_eq!((r.kind, r.progress), (None, None));
    }

    #[test]
    fn query() {
        assert_eq!(parse(b"?"), Some(Osc7501::Query));
        assert_eq!(parse(b"?:states=idle"), Some(Osc7501::Query));
    }

    #[test]
    fn rejects_bad_reports_whole() {
        for bad in [
            "",
            "app=x",                      // no state
            "state=sleeping",             // unknown state
            "state=working:progress=101", // out of range
            "state=working:progress=-1",
            "state=blocked:kind=coffee",                        // unknown kind
            "state=idle:Key=x",                                 // key not lowercase
            "state=idle:averyveryverylongkey=x",                // key > 16
            "state=idle:app=",                                  // empty app
            "state=idle:app=a_b_c_d_e_f_g_h_i_j_k_l_m_n_o_p_q", // app > 32
            "state=idle:id=a//b",                               // empty segment
            "state=idle:id=1/2/3/4/5/6/7/8/9",                  // too deep
            "state=idle:msg=!!!",                               // not base64 alphabet
            "state=idle:msg=Gw==",                              // decodes to ESC (control char)
            "state=idle:title=/w==",                            // not UTF-8
            "state=idle noeq",
            "state=idle:x=a;b", // bad value char
        ] {
            assert_eq!(parse(bad.as_bytes()), None, "{bad}");
        }
        let long_title = format!("state=idle:title={}", "QUFB".repeat(65)); // 260 bytes
        assert_eq!(parse(long_title.as_bytes()), None);
        let huge = format!("state=idle:other={}", "a".repeat(5000));
        assert_eq!(parse(huge.as_bytes()), None);
        assert_eq!(parse(b"state=idle:\xff=1"), None);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        assert_eq!(report("state=idle:future=1").state, ProgramState::Idle);
    }

    #[test]
    fn base64_round_trips_lengths() {
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(decode_base64("YQ==").unwrap(), b"a");
        assert_eq!(decode_base64("YWI=").unwrap(), b"ab");
        assert_eq!(decode_base64("YWJj").unwrap(), b"abc");
        assert_eq!(decode_base64("YWJjZA").unwrap(), b"abcd");
        assert_eq!(decode_base64("Y"), None);
    }

    #[test]
    fn records_priority_and_lifetime() {
        let mut recs = ProgramRecords::default();
        assert!(recs.apply(report("state=done:id=sub")));
        assert!(recs.apply(report("state=working")));
        assert_eq!(recs.top().unwrap().state, ProgramState::Working);
        assert!(recs.apply(report("state=blocked:kind=question:id=sub")));
        assert_eq!(recs.top().unwrap().state, ProgramState::Blocked);
        // Same report again: no change.
        assert!(!recs.apply(report("state=blocked:kind=question:id=sub")));
        // A new prompt ends working/blocked records.
        assert!(recs.end_of_program());
        assert!(recs.is_empty());
        recs.apply(report("state=error"));
        recs.apply(report("state=working:id=x"));
        assert!(recs.end_of_program());
        assert_eq!(recs.top().unwrap().state, ProgramState::Error);
        assert!(recs.apply(report("state=clear")));
        assert!(recs.top().is_none());
        assert!(!recs.apply(report("state=clear")));
    }

    #[test]
    fn newest_wins_among_equal_priority() {
        let mut recs = ProgramRecords::default();
        recs.apply(report("state=done:id=a:msg=YQ=="));
        recs.apply(report("state=done:id=b:msg=Yg=="));
        assert_eq!(recs.top().unwrap().msg.as_deref(), Some("b"));
        recs.apply(report("state=done:id=a:msg=YQ=="));
        assert_eq!(recs.top().unwrap().msg.as_deref(), Some("a"));
    }

    #[test]
    fn evicts_least_recently_updated() {
        let mut recs = ProgramRecords::default();
        for i in 0..MAX_RECORDS + 5 {
            recs.apply(report(&format!("state=idle:id=r{i}")));
        }
        assert_eq!(recs.records.len(), MAX_RECORDS);
        assert!(!recs.records.contains_key(&Some("r0".to_string())));
        assert!(recs.records.contains_key(&Some(format!("r{}", MAX_RECORDS + 4))));
    }
}
