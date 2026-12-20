//! Performance diagnostics: frame and main-thread probes (always compiled, off until
//! turned on) and the ⌥⌘D overlay. The benchmark mode reads the same probes.
//!
//! - Frame work: time spent snapshotting, laying out and painting terminal panels,
//!   summed per frame. Frames are told apart by a quiet gap between paints.
//! - Stalls: a 2 ms timer on the main thread; how late it fires is the longest stretch
//!   the main thread was busy (a frame, an event, anything).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{App, Global, IntoElement, ParentElement, Styled, div, px, rgb};

/// Samples kept for the overlay graph and the rolling percentiles.
const HISTORY: usize = 240;
/// Paints closer together than this belong to the same frame.
const FRAME_GAP: Duration = Duration::from_micros(1500);
/// Interval of the main-thread stall timer.
pub const STALL_TICK: Duration = Duration::from_millis(2);

static ENABLED: AtomicBool = AtomicBool::new(false);
/// Frames started since launch (counted while probes are on).
static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PROBE: Mutex<Probe> = Mutex::new(Probe::new());

/// Whether probes record. Cheap: one relaxed atomic load.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Everything recorded since the last [`take_samples`].
#[derive(Clone, Debug, Default)]
pub struct Samples {
    /// Terminal panel work per frame (ms).
    pub frame_work_ms: Vec<f64>,
    /// Time between the starts of consecutive frames (ms).
    pub frame_interval_ms: Vec<f64>,
    /// Main-thread timer lateness (ms).
    pub stall_ms: Vec<f64>,
    /// Rows whose content changed, per frame.
    pub dirty_rows: Vec<u32>,
}

struct Probe {
    frame_start: Option<Instant>,
    last_end: Option<Instant>,
    frame_work: Duration,
    frame_dirty: u32,
    samples: Samples,
    /// Rolling window for the overlay: (frame work ms, interval ms).
    recent: VecDeque<(f64, f64)>,
    recent_stall_max: f64,
}

impl Probe {
    const fn new() -> Self {
        Self {
            frame_start: None,
            last_end: None,
            frame_work: Duration::ZERO,
            frame_dirty: 0,
            samples: Samples {
                frame_work_ms: Vec::new(),
                frame_interval_ms: Vec::new(),
                stall_ms: Vec::new(),
                dirty_rows: Vec::new(),
            },
            recent: VecDeque::new(),
            recent_stall_max: 0.0,
        }
    }

    fn close_frame(&mut self, next_start: Instant) {
        if let Some(start) = self.frame_start {
            let work = self.frame_work.as_secs_f64() * 1e3;
            let interval = next_start.duration_since(start).as_secs_f64() * 1e3;
            self.samples.frame_work_ms.push(work);
            self.samples.frame_interval_ms.push(interval);
            self.samples.dirty_rows.push(self.frame_dirty);
            if self.recent.len() == HISTORY {
                self.recent.pop_front();
            }
            self.recent.push_back((work, interval));
        }
    }
}

impl Probe {
    fn begin(&mut self, now: Instant) {
        let new_frame = self
            .last_end
            .is_none_or(|end| now.duration_since(end) > FRAME_GAP);
        if new_frame {
            FRAMES.fetch_add(1, Ordering::Relaxed);
            self.close_frame(now);
            self.frame_start = Some(now);
            self.frame_work = Duration::ZERO;
            self.frame_dirty = 0;
        }
    }

    fn end(&mut self, start: Instant, now: Instant, dirty_rows: u32) {
        self.frame_work += now.duration_since(start);
        self.frame_dirty += dirty_rows;
        self.last_end = Some(now);
    }
}

fn probe() -> std::sync::MutexGuard<'static, Probe> {
    PROBE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Marks the start of one panel's work in this frame.
pub fn panel_begin() -> Option<Instant> {
    if !enabled() {
        return None;
    }
    let now = Instant::now();
    probe().begin(now);
    Some(now)
}

/// Marks the end of the work started by [`panel_begin`].
pub fn panel_end(start: Option<Instant>, dirty_rows: u32) {
    let Some(start) = start else { return };
    probe().end(start, Instant::now(), dirty_rows);
}

pub fn record_stall(late_ms: f64) {
    let mut p = probe();
    p.samples.stall_ms.push(late_ms);
    p.recent_stall_max = p.recent_stall_max.max(late_ms);
}

/// Returns and clears the recorded samples (benchmarks).
pub fn take_samples() -> Samples {
    std::mem::take(&mut probe().samples)
}

/// Starts the main-thread stall timer. It stops when probes are turned off.
pub fn start_stall_monitor(cx: &mut App) {
    cx.spawn(async move |cx| {
        while enabled() {
            let start = Instant::now();
            cx.background_executor().timer(STALL_TICK).await;
            let late = start.elapsed().saturating_sub(STALL_TICK).as_secs_f64() * 1e3;
            record_stall(late);
        }
    })
    .detach();
}

/// A benchmark waiting for a typed character to appear on screen.
struct PaintWatch {
    marker: char,
    target: usize,
    since: Instant,
}

static WATCH_ACTIVE: AtomicBool = AtomicBool::new(false);
static PAINT_WATCH: Mutex<Option<PaintWatch>> = Mutex::new(None);
static PAINT_LATENCIES: Mutex<Vec<f64>> = Mutex::new(Vec::new());

/// Waits until `target` copies of `marker` are on screen, then records the time since
/// `since` (key-to-paint latency).
pub fn watch_paint(marker: char, target: usize, since: Instant) {
    *PAINT_WATCH.lock().unwrap_or_else(|e| e.into_inner()) = Some(PaintWatch {
        marker,
        target,
        since,
    });
    WATCH_ACTIVE.store(true, Ordering::Release);
}

/// Called by each panel after it takes its snapshot. Does nothing unless a watch is set.
pub fn check_paint(count: impl FnOnce(char) -> usize) {
    if !WATCH_ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let mut watch = PAINT_WATCH.lock().unwrap_or_else(|e| e.into_inner());
    let Some(w) = watch.as_ref() else { return };
    if count(w.marker) >= w.target {
        let ms = w.since.elapsed().as_secs_f64() * 1e3;
        PAINT_LATENCIES.lock().unwrap_or_else(|e| e.into_inner()).push(ms);
        *watch = None;
        WATCH_ACTIVE.store(false, Ordering::Release);
    }
}

static HOVER_REQUESTED: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
/// (milliseconds, frames late) per card.
static HOVER_LATENCIES: Mutex<Vec<(f64, u64)>> = Mutex::new(Vec::new());

/// The bench asked for a hover card at `at`.
pub fn hover_requested(at: Instant) {
    *HOVER_REQUESTED.lock().unwrap_or_else(|e| e.into_inner()) = Some((at, FRAMES.load(Ordering::Relaxed)));
}

/// A hover card was built for this frame: records the time since it was requested and
/// how many frames started in between. The card is built before the frame's terminal
/// panels, so a card in the first frame after the request is 0 frames late.
pub fn hover_drawn() {
    if !enabled() {
        return;
    }
    if let Some((at, frames)) = HOVER_REQUESTED.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let late = FRAMES.load(Ordering::Relaxed).saturating_sub(frames);
        HOVER_LATENCIES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((at.elapsed().as_secs_f64() * 1e3, late));
    }
}

/// Card latencies: (milliseconds, frames late) per card.
pub fn take_hover_latencies() -> Vec<(f64, u64)> {
    std::mem::take(&mut *HOVER_LATENCIES.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn take_paint_latencies() -> Vec<f64> {
    std::mem::take(&mut *PAINT_LATENCIES.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Longest and total time of named pieces of main-thread work, to find what causes stalls.
#[derive(Clone, Copy, Debug, Default)]
struct SpanStat {
    max_ms: f64,
    total_ms: f64,
    count: u64,
    over_8ms: u64,
}

static SPANS: Mutex<std::collections::BTreeMap<&'static str, SpanStat>> =
    Mutex::new(std::collections::BTreeMap::new());

/// Times the enclosing scope while probes are on.
pub struct Span {
    name: &'static str,
    start: Instant,
}

impl Drop for Span {
    fn drop(&mut self) {
        let ms = self.start.elapsed().as_secs_f64() * 1e3;
        let mut spans = SPANS.lock().unwrap_or_else(|e| e.into_inner());
        let s = spans.entry(self.name).or_default();
        s.max_ms = s.max_ms.max(ms);
        s.total_ms += ms;
        s.count += 1;
        if ms > 8.0 {
            s.over_8ms += 1;
        }
    }
}

pub fn span(name: &'static str) -> Option<Span> {
    enabled().then(|| Span {
        name,
        start: Instant::now(),
    })
}

/// Returns and clears the span statistics as JSON.
pub fn take_spans() -> serde_json::Value {
    let spans = std::mem::take(&mut *SPANS.lock().unwrap_or_else(|e| e.into_inner()));
    serde_json::Value::Object(
        spans
            .into_iter()
            .map(|(name, s)| {
                (
                    name.to_owned(),
                    serde_json::json!({"max_ms": s.max_ms, "total_ms": s.total_ms,
                                       "count": s.count, "over_8ms": s.over_8ms}),
                )
            })
            .collect(),
    )
}

/// Percentile of an unsorted list (sorts a copy).
pub fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() as f64 - 1.0) * p).round() as usize]
}

/// Per-tab numbers the overlay shows, gathered by the workspace.
#[derive(Clone, Debug)]
pub struct TabLine {
    pub title: String,
    pub parse_mb_s: f64,
    pub grid_mb: f64,
}

/// Whether the overlay is showing (toggled with ⌥⌘D).
#[derive(Clone, Copy, Debug, Default)]
pub struct DiagnosticsOverlay(pub bool);

impl Global for DiagnosticsOverlay {}

/// ⌥⌘D: flips Settings › Advanced › Performance diagnostics (saved), which then shows
/// or hides the overlay. If settings.json can't be written, it flips for this run only.
pub fn toggle(cx: &mut App) {
    let on = !cx.try_global::<DiagnosticsOverlay>().is_some_and(|o| o.0);
    if crate::settings_watch::update(cx, |s| s.advanced.diagnostics = on).is_err() {
        set_overlay(on, cx);
    }
}

/// Shows or hides the overlay (and starts or stops the probes behind it).
pub fn set_overlay(on: bool, cx: &mut App) {
    if cx.try_global::<DiagnosticsOverlay>().is_some_and(|o| o.0) == on {
        return;
    }
    let was_enabled = enabled();
    set_enabled(on);
    if on && !was_enabled {
        start_stall_monitor(cx);
    }
    cx.set_global(DiagnosticsOverlay(on));
}

/// Resident memory of this process in MB.
pub fn resident_mb() -> f64 {
    #[cfg(target_os = "macos")]
    {
        let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_taskinfo>() as i32;
        // SAFETY: proc_pidinfo writes at most `size` bytes into `info`.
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
            return info.pti_resident_size as f64 / (1024.0 * 1024.0);
        }
    }
    0.0
}

/// The overlay box. `tabs` are the tabs of the window it is drawn in.
pub fn overlay(tabs: &[TabLine]) -> impl IntoElement {
    let (works, intervals, stall_max) = {
        let mut p = probe();
        let works: Vec<f64> = p.recent.iter().map(|r| r.0).collect();
        let intervals: Vec<f64> = p.recent.iter().map(|r| r.1).collect();
        let stall = p.recent_stall_max;
        p.recent_stall_max = 0.0;
        (works, intervals, stall)
    };
    let fps = {
        let mean = intervals.iter().rev().take(60).sum::<f64>() / intervals.len().clamp(1, 60) as f64;
        if mean > 0.0 { 1000.0 / mean } else { 0.0 }
    };
    let line = |text: String| div().child(text);
    let graph =
        div()
            .flex()
            .items_end()
            .h(px(32.))
            .gap(px(0.5))
            .children(works.iter().rev().take(120).rev().map(|ms| {
                let h = (ms / 8.0 * 32.0).clamp(1.0, 32.0) as f32;
                let colour = if *ms > 8.0 {
                    theme::status::error_text()
                } else {
                    theme::status::running()
                };
                div().w(px(1.5)).h(px(h)).bg(rgb(colour))
            }));
    div()
        .absolute()
        .top(px(8.))
        .right(px(8.))
        .w(px(300.))
        .p(px(8.))
        .rounded(px(6.))
        .bg(gpui::rgba(0x000000d9))
        .border_1()
        .border_color(rgb(theme::border::divider()))
        .font_family(theme::font::TERMINAL)
        .text_size(px(11.))
        .text_color(rgb(theme::text::primary()))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(line(format!(
            "{fps:5.1} fps   frame p50 {:.2} ms  p99 {:.2} ms",
            percentile(&works, 0.5),
            percentile(&works, 0.99)
        )))
        .child(line(format!(
            "main-thread stall max {stall_max:.1} ms   RSS {:.0} MB",
            resident_mb()
        )))
        .child(graph)
        .child(line("glyph atlas: managed by GPUI (not exposed)".to_owned()))
        .children(tabs.iter().map(|t| {
            line(format!(
                "{:<14.14} {:6.1} MB/s  grid {:5.1} MB",
                t.title, t.parse_mb_s, t.grid_mb
            ))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_pick_the_right_sample() {
        let v: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(percentile(&v, 0.5), 51.0);
        assert_eq!(percentile(&v, 0.99), 99.0);
        assert_eq!(percentile(&v, 1.0), 100.0);
        assert_eq!(percentile(&[], 0.5), 0.0);
    }

    #[test]
    fn paints_close_together_form_one_frame() {
        // A local probe with explicit times: other tests paint through the global one.
        let mut p = Probe::new();
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        // Frame 1: two panels back to back. Frame 2 starts 5 ms later. A third paint
        // closes frame 2 so it is counted.
        p.begin(ms(0));
        p.end(ms(0), ms(1), 3);
        p.begin(ms(1));
        p.end(ms(1), ms(2), 2);
        p.begin(ms(7));
        p.end(ms(7), ms(8), 1);
        p.begin(ms(14));
        let s = p.samples;
        assert_eq!(s.dirty_rows, vec![5, 1]);
        assert_eq!(s.frame_work_ms, vec![2.0, 1.0]);
        assert_eq!(s.frame_interval_ms, vec![7.0, 7.0]);
    }
}
