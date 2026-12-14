//! Benchmarks that need no window: the real `TerminalCore` (PTY → reader thread →
//! parser) plus the visible-row snapshot the renderer takes each frame.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::{Duration, Instant};

use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
use futures::channel::mpsc::UnboundedReceiver;
use term::snapshot::GridSnapshot;
use term::{ShellSpec, SpawnOptions, TermEvent, TermSize, TerminalCore};

use crate::fixtures::{COLS, Fixtures, ROWS};

/// Metric name → value. Names end in their unit (`_ms`, `_s`, `_mb`, `_mb_s`).
pub type Metrics = BTreeMap<String, f64>;

pub fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() as f64 - 1.0) * p).round() as usize]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// Runs of the quick benchmarks; each metric keeps its median, so one noisy run (a
/// background app waking up) is not reported as a regression.
const ROUNDS: usize = 3;

pub fn run_all(fx: &Fixtures, out: &mut Metrics) {
    let mut rounds: Vec<Metrics> = Vec::new();
    for round in 1..=ROUNDS {
        println!("round {round} of {ROUNDS}");
        let mut m = Metrics::new();
        parse_only(fx, &mut m);
        pty_throughput(fx, &mut m);
        yes_head(&mut m);
        rounds.push(m);
    }
    for key in rounds[0].keys() {
        let values: Vec<f64> = rounds.iter().filter_map(|m| m.get(key).copied()).collect();
        out.insert(key.clone(), percentile(&values, 0.5));
    }
    scrollback(fx, out);
}

/// Parser speed per content type, and how long one 64 KB slice holds the grid lock.
fn parse_only(fx: &Fixtures, out: &mut Metrics) {
    println!("parse only…");
    let mut holds = Vec::new();
    for (name, path) in [
        ("dense", &fx.dense),
        ("color", &fx.color),
        ("unicode", &fx.unicode),
        ("scroll_region", &fx.scroll_region),
        ("sync_tui", &fx.sync_tui),
    ] {
        let data = std::fs::read(path).expect("fixture");
        let size = TermSize::new(COLS, ROWS, 8, 16);
        let config = Config {
            scrolling_history: 10_000,
            ..Config::default()
        };
        let mut term = Term::new(config, &size, VoidListener);
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        let start = Instant::now();
        for chunk in data.chunks(64 * 1024) {
            let t = Instant::now();
            parser.advance(&mut term, chunk);
            holds.push(ms(t.elapsed()));
        }
        let secs = start.elapsed().as_secs_f64();
        out.insert(format!("parse_{name}_mb_s"), data.len() as f64 / secs / 1e6);
    }
    out.insert("lock_hold_64k_p99_ms".into(), percentile(&holds, 0.99));
}

fn spawn(cmd: &str, scrollback: usize) -> (TerminalCore, UnboundedReceiver<TermEvent>) {
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let options = SpawnOptions {
        shell: ShellSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), cmd.into()],
        },
        cwd: Some(std::env::temp_dir()),
        extra_env: HashMap::new(),
        scrollback_lines: scrollback,
        record_to: None,
        cursor: term::snapshot::CursorKind::Block,
    };
    let core = TerminalCore::spawn(options, TermSize::new(COLS, ROWS, 8, 16), tx).expect("spawn");
    (core, rx)
}

fn cat(path: &Path) -> String {
    format!("cat '{}'", path.display())
}

/// N tabs `cat` a file while a simulated UI thread ticks at 120 Hz, locking every tab's
/// grid and copying its visible rows as the renderer does.
fn tabs_with_ui(cmds: &[String], scrollback: usize) -> (f64, Vec<f64>) {
    // The app's main thread runs as user-interactive; measure the copy the same way.
    // SAFETY: only changes the scheduling class of this thread.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
    let mut cores: Vec<_> = cmds.iter().map(|c| spawn(c, scrollback)).collect();
    let start = Instant::now();
    let mut done = vec![None; cores.len()];
    let mut frames = Vec::new();
    let tick = Duration::from_micros(8_333);
    let mut next = Instant::now();
    while done.iter().any(Option::is_none) && start.elapsed() < Duration::from_secs(300) {
        let f0 = Instant::now();
        for (i, (core, rx)) in cores.iter_mut().enumerate() {
            while let Ok(event) = rx.try_recv() {
                if let TermEvent::Exited(_) = event {
                    done[i].get_or_insert(start.elapsed());
                }
            }
            if core.take_dirty() {
                let term = core.term().lock();
                std::hint::black_box(GridSnapshot::capture(&term));
            }
        }
        frames.push(ms(f0.elapsed()));
        next += tick;
        match next.checked_duration_since(Instant::now()) {
            Some(wait) => std::thread::sleep(wait),
            None => next = Instant::now(),
        }
    }
    let worst = done.iter().flatten().max().copied().unwrap_or(start.elapsed());
    (worst.as_secs_f64(), frames)
}

fn pty_throughput(fx: &Fixtures, out: &mut Metrics) {
    println!("PTY throughput…");
    let (secs, frames) = tabs_with_ui(&[cat(&fx.dense)], 10_000);
    out.insert("cat_100mb_1tab_s".into(), secs);
    out.insert("ui_snapshot_1tab_p99_ms".into(), percentile(&frames, 0.99));
    let four = vec![cat(&fx.dense); 4];
    let (secs, frames) = tabs_with_ui(&four, 10_000);
    out.insert("cat_100mb_4tabs_s".into(), secs);
    out.insert("ui_snapshot_4tabs_p99_ms".into(), percentile(&frames, 0.99));
    let mixed = vec![
        cat(&fx.color),
        cat(&fx.sync_tui),
        cat(&fx.unicode),
        cat(&fx.scroll_region),
    ];
    let (secs, frames) = tabs_with_ui(&mixed, 10_000);
    out.insert("mixed_4tabs_s".into(), secs);
    out.insert("ui_snapshot_mixed_p99_ms".into(), percentile(&frames, 0.99));
}

fn yes_head(out: &mut Metrics) {
    println!("yes | head…");
    let (secs, _) = tabs_with_ui(&["yes | head -n 10000000".to_owned()], 10_000);
    out.insert("yes_10m_lines_s".into(), secs);
}

/// Resident memory of this process in MB.
fn rss_mb() -> f64 {
    // SAFETY: zeroed is a valid proc_taskinfo; proc_pidinfo writes at most `size` bytes.
    let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_taskinfo>() as i32;
    let n = unsafe {
        libc::proc_pidinfo(
            std::process::id() as i32,
            libc::PROC_PIDTASKINFO,
            0,
            (&mut info as *mut libc::proc_taskinfo).cast(),
            size,
        )
    };
    if n == size {
        info.pti_resident_size as f64 / (1024.0 * 1024.0)
    } else {
        0.0
    }
}

/// Snapshot cost with a full 1,000,000-line history vs a fresh tab, memory, and how long
/// a resize keeps the caller (the UI thread in the app) busy.
fn scrollback(fx: &Fixtures, out: &mut Metrics) {
    println!("1M-line scrollback…");
    let rss0 = rss_mb();
    let (core, mut rx) = spawn(&cat(&fx.million), 1_000_000);
    loop {
        if let Ok(TermEvent::Exited(_)) = rx.try_recv() {
            break;
        }
        core.take_dirty();
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(300));
    out.insert("scrollback_1m_rss_mb".into(), rss_mb() - rss0);
    let once = |core: &TerminalCore| {
        let t = Instant::now();
        let term = core.term().lock();
        std::hint::black_box(GridSnapshot::capture(&term));
        drop(term);
        ms(t.elapsed())
    };
    // Same screen content (the file's first lines), almost no history.
    let fresh_cmd = format!("head -n {} '{}'; sleep 5", ROWS + 5, fx.million.display());
    let (fresh_core, _rx) = spawn(&fresh_cmd, 1_000_000);
    std::thread::sleep(Duration::from_millis(300));
    // Alternate between the tabs so a change in CPU clock affects both alike.
    let (mut full_s, mut top_s, mut fresh_s) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..500 {
        full_s.push(once(&core));
        fresh_s.push(once(&fresh_core));
    }
    core.term().lock().scroll_display(Scroll::Top);
    for _ in 0..500 {
        top_s.push(once(&core));
        fresh_s.push(once(&fresh_core));
    }
    core.term().lock().scroll_display(Scroll::Bottom);
    let (full, top, fresh) = (
        percentile(&full_s, 0.5),
        percentile(&top_s, 0.5),
        percentile(&fresh_s, 0.5),
    );
    out.insert("snapshot_fresh_p50_ms".into(), fresh);
    out.insert("snapshot_1m_p50_ms".into(), full);
    out.insert("snapshot_1m_top_p50_ms".into(), top);
    // Compared with a small floor so timer noise on sub-0.1 ms numbers is not a "regression".
    out.insert(
        "snapshot_1m_vs_fresh_ratio".into(),
        (full.max(top) + 0.05) / (fresh + 0.05),
    );

    let t = Instant::now();
    core.resize(TermSize::new(COLS - 37, ROWS, 8, 16));
    out.insert("resize_call_1m_ms".into(), ms(t.elapsed()));
    let t = Instant::now();
    while core.term().lock().grid().columns() != (COLS - 37) as usize && t.elapsed() < Duration::from_secs(30)
    {
        std::thread::sleep(Duration::from_millis(2));
    }
    out.insert("reflow_1m_s".into(), t.elapsed().as_secs_f64());
}
