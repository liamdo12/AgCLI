//! Spike S3: own PTY reader loop over alacritty_terminal's tty + parser,
//! OSC 7 / OSC 133 scanning, exit-code reaping, ZDOTDIR trampoline.
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty::{self, Options, Shell};
use alacritty_terminal::vte::ansi::Processor;
use alacritty_terminal::vte::{Parser, Perform};

#[derive(Debug, Clone)]
enum Msg {
    Osc(String),
    Bell,
    Wakeup,
    Exit(i32),
}

#[derive(Clone)]
struct Proxy(mpsc::Sender<Msg>);
impl EventListener for Proxy {
    fn send_event(&self, e: Event) {
        if let Event::Bell = e {
            let _ = self.0.send(Msg::Bell);
        }
    }
}

struct Size(usize, usize);
impl Dimensions for Size {
    fn total_lines(&self) -> usize { self.1 }
    fn screen_lines(&self) -> usize { self.1 }
    fn columns(&self) -> usize { self.0 }
}

struct OscScan(Vec<String>);
impl Perform for OscScan {
    fn osc_dispatch(&mut self, params: &[&[u8]], _bell: bool) {
        match params.first() {
            Some(&b"7") | Some(&b"133") => {
                let s: Vec<String> = params.iter().map(|p| String::from_utf8_lossy(p).into()).collect();
                self.0.push(s.join(";"));
            }
            _ => {}
        }
    }
}

const ZSHENV: &str = r#"
if [[ -n "$VTT_ORIG_ZDOTDIR" ]]; then ZDOTDIR="$VTT_ORIG_ZDOTDIR"; else unset ZDOTDIR; fi
unset VTT_ORIG_ZDOTDIR
[[ -f "${ZDOTDIR:-$HOME}/.zshenv" ]] && source "${ZDOTDIR:-$HOME}/.zshenv"
if [[ -o interactive ]]; then
  _vtt_precmd() { local ret=$?; [[ -n $_vtt_running ]] && printf '\e]133;D;%s\a' $ret; _vtt_running=; printf '\e]7;file://%s%s\a' "$HOST" "$PWD"; printf '\e]133;A\a'; }
  _vtt_preexec() { printf '\e]133;C\a'; _vtt_running=1; }
  typeset -ga precmd_functions preexec_functions
  precmd_functions+=(_vtt_precmd); preexec_functions+=(_vtt_preexec)
fi
"#;

fn main() {
    let zdot = std::env::temp_dir().join("vtt-spike-zdotdir");
    std::fs::create_dir_all(&zdot).unwrap();
    std::fs::write(zdot.join(".zshenv"), ZSHENV).unwrap();

    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let mut env = HashMap::new();
    env.insert("TERM".into(), "xterm-256color".into());
    env.insert("COLORTERM".into(), "truecolor".into());
    env.insert("TERM_PROGRAM".into(), "VerticalTabTerminal".into());
    env.insert("LANG".into(), "en_US.UTF-8".into());
    env.insert("ZDOTDIR".into(), zdot.display().to_string());
    if let Ok(o) = std::env::var("VTT_S4_OUT") { env.insert("VTT_S4_OUT".into(), o); }
    if let Ok(z) = std::env::var("ZDOTDIR") { env.insert("VTT_ORIG_ZDOTDIR".into(), z); }
    let opts = Options {
        shell: Some(Shell::new(shell.clone(), vec!["-l".into()])),
        working_directory: std::env::var("HOME").ok().map(Into::into),
        drain_on_exit: true,
        env,
        ..Default::default()
    };
    let (cols, rows) = (100usize, 30usize);
    let ws = WindowSize { num_lines: rows as u16, num_cols: cols as u16, cell_width: 8, cell_height: 20 };
    let pty = tty::new(&opts, ws, 0).expect("spawn pty");
    let pid = pty.child().id() as libc::pid_t;
    let master_fd = { use std::os::fd::AsRawFd; pty.file().as_raw_fd() };
    // alacritty sets the master non-blocking for its own poll loop; we use blocking threads.
    unsafe { libc::fcntl(master_fd, libc::F_SETFL, libc::fcntl(master_fd, libc::F_GETFL) & !libc::O_NONBLOCK) };
    let mut reader = pty.file().try_clone().unwrap();
    let mut writer = pty.file().try_clone().unwrap();

    let (tx, rx) = mpsc::channel::<Msg>();
    let term = Arc::new(FairMutex::new(Term::new(Config::default(), &Size(cols, rows), Proxy(tx.clone()))));

    // Reader thread: scan OSC, feed parser, coalesce wakeups.
    let t2 = term.clone();
    let rtx = tx.clone();
    let dirty = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let d2 = dirty.clone();
    let mut total = 0usize;
    let reader_thread = std::thread::spawn(move || {
        let mut buf = vec![0u8; 65536];
        let mut proc: Processor = Processor::new();
        let mut scan_parser = Parser::new();
        let mut scan = OscScan(Vec::new());
        loop {
            let n = match reader.read(&mut buf) { Ok(0) | Err(_) => break, Ok(n) => n };
            total += n;
            scan_parser.advance(&mut scan, &buf[..n]);
            for s in scan.0.drain(..) { let _ = rtx.send(Msg::Osc(s)); }
            proc.advance(&mut *t2.lock(), &buf[..n]);
            if !d2.swap(true, std::sync::atomic::Ordering::AcqRel) { let _ = rtx.send(Msg::Wakeup); }
        }
        total
    });
    // Waiter thread: reap exit status ourselves.
    let wtx = tx.clone();
    std::thread::spawn(move || {
        let mut status = 0;
        let r = unsafe { libc::waitpid(pid, &mut status, 0) };
        let code = if r == pid && libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { -1 };
        let _ = wtx.send(Msg::Exit(code));
    });

    let start = Instant::now();
    let script: &[&[u8]] = &[
        b"true\r", b"false\r", b"cd /tmp\r", b"sleep 1\r",
        b"printf '\\e[38;2;255;100;0mTRUECOLOR\\e[0m\\n'\r", b"printf '\\a'\r",
        b"print -r -- \"$PATH\" > \"$VTT_S4_OUT\"\r", b"exit 3\r",
    ];
    let mut prompts = 0usize;
    let mut sent = 0usize;
    let mut wakeups = 0usize;
    let mut fg_samples = Vec::new();
    loop {
        match rx.recv_timeout(Duration::from_secs(8)) {
            Ok(Msg::Wakeup) => { wakeups += 1; dirty.store(false, std::sync::atomic::Ordering::Release); }
            Ok(Msg::Osc(s)) => {
                println!("[{:>5}ms] OSC {s}", start.elapsed().as_millis());
                if s == "133;C" {
                    std::thread::sleep(Duration::from_millis(150));
                    let fg = unsafe { libc::tcgetpgrp(master_fd) };
                    fg_samples.push((fg, fg != pid));
                }
                if s == "133;A" {
                    prompts += 1;
                    if sent < script.len() { writer.write_all(script[sent]).unwrap(); sent += 1; }
                }
            }
            Ok(Msg::Bell) => println!("[{:>5}ms] BELL", start.elapsed().as_millis()),
            Ok(Msg::Exit(c)) => { println!("[{:>5}ms] EXIT code={c}", start.elapsed().as_millis()); break; }
            Err(_) => { println!("TIMEOUT (prompts={prompts}, sent={sent})"); break; }
        }
    }
    let wait_start = Instant::now();
    while !reader_thread.is_finished() && wait_start.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let reader_eof = reader_thread.is_finished();
    println!("prompts={prompts} wakeups={wakeups} reader_eof_after_exit={reader_eof} fg_samples(pgid, running)={fg_samples:?} shell_pid={pid}");
    let t = term.lock();
    println!("--- visible grid (non-empty lines) ---");
    for l in 0..t.screen_lines() as i32 {
        let row = &t.grid()[Line(l)];
        let s: String = (0..t.columns()).map(|c| row[Column(c)].c).collect();
        let s = s.trim_end();
        if !s.is_empty() { println!("{s}"); }
    }
    let row_has_truecolor = (0..t.screen_lines() as i32).any(|l| {
        let row = &t.grid()[Line(l)];
        (0..t.columns()).any(|c| matches!(row[Column(c)].fg, alacritty_terminal::vte::ansi::Color::Spec(rgb) if rgb.r == 255 && rgb.g == 100))
    });
    println!("truecolor cell found: {row_has_truecolor}");
    drop(t);
    std::process::exit(0);
}
