//! `--bench` mode: opens a window with scripted tabs, measures frames, main-thread
//! stalls and typing latency with the diagnostics probes, writes a JSON report and quits.
//! It runs on a throwaway data folder, so the user's session is never touched.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{App, Keystroke, Modifiers};
use model::Session;
use serde_json::json;
use term::ShellSpec;

use crate::diagnostics::{self, percentile};
use crate::terminal_session::BENCH_SHELL;
use crate::workspace::Workspace;

/// What the tabs run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scenario {
    /// Four panels, each streaming a different fixture file in a loop.
    Stream4,
    /// Three panels streaming; the focused one runs `cat` and receives synthetic keys.
    Latency,
    /// Four idle panels (nothing should be drawn).
    Idle,
    /// Four panels replaying a `.vttrec` recording at full speed.
    Replay(PathBuf),
    /// Four panels streaming while a tab hover card opens and closes every 200 ms.
    Hover,
    /// Four panels streaming while the tab bar switches between vertical and horizontal
    /// every 500 ms.
    Switch,
}

impl Scenario {
    pub fn parse(name: &str, replay: Option<PathBuf>) -> Option<Self> {
        match name {
            "stream4" => Some(Self::Stream4),
            "latency" => Some(Self::Latency),
            "idle" => Some(Self::Idle),
            "hover" => Some(Self::Hover),
            "switch" => Some(Self::Switch),
            "replay" => replay.map(Self::Replay),
            _ => None,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Stream4 => "stream4",
            Self::Latency => "latency",
            Self::Idle => "idle",
            Self::Replay(_) => "replay",
            Self::Hover => "hover",
            Self::Switch => "switch",
        }
    }
}

#[derive(Clone, Debug)]
pub struct BenchOptions {
    pub scenario: Scenario,
    pub seconds: u64,
    pub maximize: bool,
    /// Folder with the fixture files made by `cargo xbench` (`dense-100mb.txt`, …).
    pub fixtures: PathBuf,
    pub out: PathBuf,
    /// This executable, used to replay recordings (`--play`).
    pub exe: PathBuf,
}

const WARMUP: Duration = Duration::from_secs(3);
/// Time between synthetic key presses in the latency scenario.
const KEY_INTERVAL: Duration = Duration::from_millis(100);

fn shell_script(options: &BenchOptions) -> String {
    let f = options.fixtures.display();
    let replay = match &options.scenario {
        Scenario::Replay(path) => format!(
            "while :; do '{}' --play '{}' --speed max; done",
            options.exe.display(),
            path.display()
        ),
        _ => String::new(),
    };
    let stream = |file: &str| format!("while :; do cat '{f}/{file}'; done");
    match options.scenario {
        Scenario::Idle => "exec sleep 100000".to_owned(),
        Scenario::Replay(_) => replay,
        Scenario::Stream4 | Scenario::Latency | Scenario::Hover | Scenario::Switch => format!(
            "case \"$PWD\" in \
               */w1) {};; */w2) {};; */w3) {};; */w4) {};; \
               */typing) exec cat;; \
               *) exec sleep 100000;; esac",
            stream("color-30mb.txt"),
            stream("sync-tui-30mb.txt"),
            stream("dense-100mb.txt"),
            stream("unicode-30mb.txt"),
        ),
    }
}

fn bench_session(options: &BenchOptions) -> Session {
    let dir = |name: &str| {
        let path = options.fixtures.join("tabs").join(name);
        let _ = std::fs::create_dir_all(&path);
        path
    };
    let names: [&str; 4] = match options.scenario {
        Scenario::Latency => ["typing", "w1", "w2", "w3"],
        _ => ["w1", "w2", "w3", "w4"],
    };
    let tabs: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(i, name)| json!({"id": i + 1, "group": 10, "title": name, "cwd": dir(name)}))
        .collect();
    let value = json!({
        "groups": [{"id": 10, "name": "Bench", "color": "blue", "cwd": options.fixtures, "collapsed": false}],
        "tabs": tabs,
        "layout": {"shown": [1, 2, 3, 4], "focused": 1,
                   "ratios": {"columns": 0.5, "left_rows": 0.5, "right_rows": 0.5}}
    });
    serde_json::from_value(value).expect("bench session is valid")
}

/// Starts the benchmark. Call once at startup instead of restoring the user's windows.
pub fn run(options: BenchOptions, cx: &mut App) {
    let _ = BENCH_SHELL.set(ShellSpec {
        program: "/bin/sh".to_owned(),
        args: vec!["-c".to_owned(), shell_script(&options)],
    });
    // Measure true idle: a blinking cursor would draw two frames a second. The bench runs
    // on a throwaway data folder, so this never touches the user's settings.
    let _ = crate::settings_watch::update(cx, |s| {
        s.appearance.cursor_blink = false;
        // The hover scenario measures the card itself, not the delay before it.
        s.tabs.preview_delay = model::settings::PreviewDelay::Instant;
    });
    crate::windows::open_workspace_window(bench_session(&options), Default::default(), cx);
    cx.activate(true);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(500)).await;
        let handle = cx.update(|cx| cx.windows().first().and_then(|w| w.downcast::<Workspace>()));
        let Some(handle) = handle else {
            tracing::error!("bench: no window");
            cx.update(|cx| cx.quit());
            return;
        };
        let any: gpui::AnyWindowHandle = handle.into();
        let _ = any.update(cx, |_, window, _| {
            window.activate_window();
            if options.maximize {
                window.zoom_window();
            }
        });
        cx.background_executor().timer(WARMUP).await;
        // Measure only a window in front: macOS draws inactive windows at 30 fps. Since
        // macOS 14 an app may not take focus while the user works in another app, so
        // keep asking for up to 10 s and record whether it worked.
        let mut active = false;
        for _ in 0..20 {
            cx.update(|cx| cx.activate(true));
            active = any
                .update(cx, |_, window, _| {
                    window.activate_window();
                    window.is_window_active()
                })
                .unwrap_or(false);
            if active {
                break;
            }
            cx.background_executor().timer(Duration::from_millis(500)).await;
        }
        cx.update(|cx| {
            diagnostics::set_enabled(true);
            diagnostics::start_stall_monitor(cx);
        });
        let _ = diagnostics::take_samples();
        let _ = diagnostics::take_paint_latencies();
        let typing = handle
            .update(cx, |ws, _, cx| {
                ws.terminal(ws.session().layout.focused)
                    .cloned()
                    .map(|s| (s, cx.entity()))
            })
            .ok()
            .flatten();
        if let Some((session, _)) = &typing {
            cx.update(|cx| session.read(cx).core().stats().start_write_log());
        }
        let parsed_before = total_parsed(&handle, cx);
        let start = Instant::now();
        let mut key_times = Vec::new();
        let run_for = Duration::from_secs(options.seconds);
        while start.elapsed() < run_for {
            if options.scenario == Scenario::Latency {
                let sched = Instant::now();
                key_times.push(sched);
                diagnostics::watch_paint('#', key_times.len(), sched);
                // Through the window, not the root view: the key is dispatched to the
                // workspace, which must not already be borrowed.
                let any: gpui::AnyWindowHandle = handle.into();
                let _ = any.update(cx, |_, window, cx| {
                    let key = Keystroke {
                        modifiers: Modifiers::default(),
                        key: "#".to_owned(),
                        key_char: Some("#".to_owned()),
                    };
                    window.dispatch_keystroke(key, cx);
                });
                cx.background_executor().timer(KEY_INTERVAL).await;
            } else if options.scenario == Scenario::Switch {
                cx.update(|cx| {
                    let _ = crate::settings_watch::update(cx, |s| {
                        s.tabs.position = match s.tabs.position {
                            model::settings::TabPosition::Vertical => {
                                model::settings::TabPosition::Horizontal
                            }
                            model::settings::TabPosition::Horizontal => {
                                model::settings::TabPosition::Vertical
                            }
                        };
                    });
                });
                cx.background_executor().timer(Duration::from_millis(500)).await;
            } else if options.scenario == Scenario::Hover {
                let tab = handle.update(cx, |ws, _, _| ws.session().tabs[1].id).ok();
                if let Some(tab) = tab {
                    let anchor = crate::hover_card::Anchor::Beside {
                        right_edge: 280.0,
                        y: 120.0,
                    };
                    diagnostics::hover_requested(Instant::now());
                    let _ = handle.update(cx, |ws, _, cx| ws.hover_tab(tab, true, anchor, cx));
                    cx.background_executor().timer(Duration::from_millis(200)).await;
                    let _ = handle.update(cx, |ws, _, cx| ws.hover_tab(tab, false, anchor, cx));
                }
                cx.background_executor().timer(Duration::from_millis(200)).await;
            } else {
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
        }
        let elapsed = start.elapsed().as_secs_f64();
        let parsed = total_parsed(&handle, cx).saturating_sub(parsed_before);
        let samples = diagnostics::take_samples();
        let paint = diagnostics::take_paint_latencies();
        let hover = diagnostics::take_hover_latencies();
        let writes = match &typing {
            Some((session, _)) => cx.update(|cx| session.read(cx).core().stats().take_write_log()),
            None => Vec::new(),
        };
        let key_to_pty = match_latencies(&key_times, &writes);
        let size = handle
            .update(cx, |_, window, _| window.bounds().size)
            .map(|s| (f32::from(s.width), f32::from(s.height)))
            .unwrap_or_default();
        let still_active = any
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false);
        let mut report = report(&options, &samples, &key_to_pty, &paint, parsed, elapsed, size);
        let hover_ms: Vec<f64> = hover.iter().map(|h| h.0).collect();
        let hover_late: Vec<f64> = hover.iter().map(|h| h.1 as f64).collect();
        report["hover_card_ms"] = stats(&hover_ms);
        report["hover_card_frames_late"] = stats(&hover_late);
        report["window_active"] = serde_json::Value::Bool(active && still_active);
        if let Err(error) = write_report(&options.out, &report) {
            tracing::error!(%error, "bench: cannot write the report");
        }
        cx.update(|cx| {
            diagnostics::set_enabled(false);
            cx.quit();
        });
    })
    .detach();
}

fn total_parsed(handle: &gpui::WindowHandle<Workspace>, cx: &mut gpui::AsyncApp) -> u64 {
    handle
        .update(cx, |ws, _, cx| {
            ws.session()
                .tabs
                .iter()
                .filter_map(|t| ws.terminal(t.id))
                .map(|s| {
                    s.read(cx)
                        .core()
                        .stats()
                        .bytes_parsed
                        .load(std::sync::atomic::Ordering::Relaxed)
                })
                .sum()
        })
        .unwrap_or(0)
}

/// For each key press, the time until the first PTY write at or after it (ms).
fn match_latencies(keys: &[Instant], writes: &[Instant]) -> Vec<f64> {
    let mut out = Vec::new();
    let mut w = 0;
    for key in keys {
        while w < writes.len() && writes[w] < *key {
            w += 1;
        }
        if let Some(write) = writes.get(w) {
            out.push(write.duration_since(*key).as_secs_f64() * 1e3);
            w += 1;
        }
    }
    out
}

fn stats(values: &[f64]) -> serde_json::Value {
    json!({
        "n": values.len(),
        "p50": percentile(values, 0.5),
        "p95": percentile(values, 0.95),
        "p99": percentile(values, 0.99),
        "max": percentile(values, 1.0),
    })
}

fn report(
    options: &BenchOptions,
    samples: &diagnostics::Samples,
    key_to_pty: &[f64],
    key_to_paint: &[f64],
    parsed: u64,
    elapsed: f64,
    size: (f32, f32),
) -> serde_json::Value {
    let median = percentile(&samples.frame_interval_ms, 0.5);
    // A frame interval longer than 1.5 refresh periods means at least one frame was skipped.
    let dropped = samples
        .frame_interval_ms
        .iter()
        .filter(|ms| median > 0.0 && **ms > median * 1.5 && **ms < 1000.0)
        .count();
    let dirty: Vec<f64> = samples.dirty_rows.iter().map(|&n| f64::from(n)).collect();
    json!({
        "scenario": options.scenario.name(),
        "seconds": elapsed,
        "maximized": options.maximize,
        "window": {"width": size.0, "height": size.1},
        "frames": samples.frame_work_ms.len(),
        "fps": if elapsed > 0.0 { samples.frame_work_ms.len() as f64 / elapsed } else { 0.0 },
        "frame_work_ms": stats(&samples.frame_work_ms),
        "frame_interval_ms": stats(&samples.frame_interval_ms),
        "dropped_frames": dropped,
        "stall_ms": stats(&samples.stall_ms),
        "dirty_rows_per_frame": stats(&dirty),
        "key_to_pty_ms": stats(key_to_pty),
        "key_to_paint_ms": stats(key_to_paint),
        "parse_mb_s": parsed as f64 / elapsed.max(1e-9) / 1e6,
        "rss_mb": diagnostics::resident_mb(),
        "spans": diagnostics::take_spans(),
    })
}

fn write_report(path: &Path, report: &serde_json::Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(report)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_key_matches_the_next_write() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let keys = [at(0), at(100), at(200)];
        let writes = [at(1), at(103), at(250)];
        let l = match_latencies(&keys, &writes);
        assert_eq!(l.len(), 3);
        assert!((l[0] - 1.0).abs() < 0.5 && (l[1] - 3.0).abs() < 0.5 && (l[2] - 50.0).abs() < 0.5);
    }

    #[test]
    fn scenarios_parse() {
        assert_eq!(Scenario::parse("stream4", None), Some(Scenario::Stream4));
        assert_eq!(Scenario::parse("replay", None), None);
        assert!(Scenario::parse("nope", None).is_none());
    }
}
