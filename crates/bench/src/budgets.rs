//! The performance budgets (PLAN.md §11.8) and the regression check against the last run.

use crate::headless::Metrics;

/// One budget: the metric must stay at or under `max` (or at or over `min`).
pub struct Budget {
    pub metric: &'static str,
    pub max: Option<f64>,
    pub min: Option<f64>,
    /// Milestone that must meet it. Earlier runs report it as "pending" instead of failing.
    pub enforced_from: Option<&'static str>,
    pub what: &'static str,
}

const fn max(metric: &'static str, limit: f64, what: &'static str) -> Budget {
    Budget {
        metric,
        max: Some(limit),
        min: None,
        enforced_from: None,
        what,
    }
}

const fn later(metric: &'static str, limit: f64, milestone: &'static str, what: &'static str) -> Budget {
    Budget {
        metric,
        max: Some(limit),
        min: None,
        enforced_from: Some(milestone),
        what,
    }
}

/// iTerm2 on the development Mac (2026-12-14): `cat` 100 MB 2.39 s, `yes | head` 10.1 s.
/// "About as fast as iTerm2" is read as within 10% of those.
pub const BUDGETS: &[Budget] = &[
    max(
        "cat_100mb_1tab_s",
        2.63,
        "cat 100 MB within 10% of iTerm2 (2.39 s)",
    ),
    max(
        "yes_10m_lines_s",
        11.1,
        "yes | head -n 10M within 10% of iTerm2 (10.1 s)",
    ),
    max(
        "lock_hold_64k_p99_ms",
        1.5,
        "parser holds the grid ≤ 1.5 ms per slice",
    ),
    max(
        "ui_snapshot_4tabs_p99_ms",
        4.0,
        "copying 4 busy grids ≤ 4 ms per frame",
    ),
    max(
        "ui_snapshot_mixed_p99_ms",
        4.0,
        "copying 4 busy grids (mixed content) ≤ 4 ms",
    ),
    max(
        "snapshot_1m_vs_fresh_ratio",
        1.10,
        "1M-line history within 10% of a fresh tab",
    ),
    max("resize_call_1m_ms", 1.0, "a resize never blocks the UI thread"),
    later(
        "scrollback_1m_rss_mb",
        256.0,
        "P8",
        "1M lines fit the 256 MB per-tab cap",
    ),
    later(
        "reflow_1m_s",
        0.25,
        "P8",
        "reflow of a 1M-line history done in 250 ms",
    ),
    max(
        "app_stream4_frame_work_ms_p99",
        8.0,
        "frame p99 ≤ 8 ms, 4 panels streaming",
    ),
    max(
        "app_stream4_max_frame_work_ms_p99",
        8.0,
        "frame p99 ≤ 8 ms, maximised window",
    ),
    max("app_replay_frame_work_ms_p99", 8.0, "frame p99 ≤ 8 ms, 4 replays"),
    max("app_stream4_stall_ms_max", 16.0, "no main-thread stall > 16 ms"),
    max(
        "app_stream4_max_stall_ms_max",
        16.0,
        "no main-thread stall > 16 ms (maximised)",
    ),
    max(
        "app_latency_stall_ms_max",
        16.0,
        "no main-thread stall > 16 ms (typing)",
    ),
    max(
        "app_replay_stall_ms_max",
        16.0,
        "no main-thread stall > 16 ms (replay)",
    ),
    max("app_stream4_dropped_ratio", 0.01, "under 1% dropped frames"),
    max(
        "app_stream4_max_dropped_ratio",
        0.01,
        "under 1% dropped frames (maximised)",
    ),
    max(
        "app_latency_key_to_pty_ms_p99",
        10.0,
        "key-to-PTY p99 < 10 ms under load",
    ),
    max(
        "app_latency_key_to_pixel_ms_p99",
        25.0,
        "key-to-pixel p99 < 25 ms under load",
    ),
    max("app_idle_fps", 0.2, "idle: no frames drawn"),
    max(
        "app_switch_frame_work_ms_p99",
        8.0,
        "frame p99 ≤ 8 ms while switching tab bar layouts",
    ),
    max(
        "app_switch_dropped_ratio",
        0.01,
        "switching tab bar layouts drops < 1% of frames",
    ),
    max(
        "app_switch_stall_ms_max",
        16.0,
        "no main-thread stall > 16 ms while switching layouts",
    ),
    max(
        "app_hover_frame_work_ms_p99",
        8.0,
        "frame p99 ≤ 8 ms while hover cards open and close",
    ),
    max(
        "app_hover_dropped_ratio",
        0.01,
        "hover cards drop no terminal frames (< 1%)",
    ),
    max(
        "app_hover_stall_ms_max",
        16.0,
        "no main-thread stall > 16 ms (hover cards)",
    ),
    max(
        "app_hover_hover_card_frames_late_max",
        0.0,
        "every hover card is drawn in the first frame after it is due",
    ),
];

fn higher_is_better(metric: &str) -> bool {
    // Idle should draw nothing, so fewer frames is better there.
    metric != "app_idle_fps" && (metric.ends_with("_mb_s") || metric.ends_with("_fps") || metric == "fps")
}

/// Differences smaller than this are timer noise, never regressions.
fn noise_floor(metric: &str) -> f64 {
    if metric.ends_with("_ms") || metric.contains("_ms_") {
        0.25
    } else if metric.ends_with("_s") {
        0.05
    } else if metric.ends_with("_mb") {
        8.0
    } else if metric.ends_with("_ratio") {
        0.02
    } else {
        0.0
    }
}

/// Metrics compared with the previous run. Counts, sizes and single worst samples
/// (`_max`, too noisy run to run; their budgets still apply) are left out.
fn compared(metric: &str) -> bool {
    !(metric.ends_with("_n")
        || metric.ends_with("_max")
        || metric.contains("_seconds")
        || metric.contains("_window_")
        || metric.ends_with("_frames")
        || metric.contains("frame_interval")
        || metric.contains("dirty_rows")
        || metric.ends_with("_maximized")
        || metric.contains("_spans_")
        // Stall percentiles are timer-wakeup noise; the worst-stall budget covers stalls.
        || metric.contains("stall_ms")
        // Card times depend on where in the refresh the request lands; the frames-late
        // budget covers the card.
        || metric.contains("hover_card_ms"))
}

/// Prints budgets and regressions; returns the number of failures.
pub fn report(metrics: &Metrics, previous: Option<&Metrics>) -> usize {
    let mut failures = 0;
    println!("\n{:<44} {:>10}  {:<10} budget", "metric", "value", "result");
    for b in BUDGETS {
        let Some(&value) = metrics.get(b.metric) else {
            continue;
        };
        let ok = b.max.is_none_or(|m| value <= m) && b.min.is_none_or(|m| value >= m);
        let result = match (ok, b.enforced_from) {
            (true, _) => "ok",
            (false, Some(_)) => "pending",
            (false, None) => {
                failures += 1;
                "FAIL"
            }
        };
        let limit = b
            .max
            .map(|m| format!("≤ {m}"))
            .or(b.min.map(|m| format!("≥ {m}")))
            .unwrap_or_default();
        let later = b
            .enforced_from
            .map(|m| format!(" (enforced from {m})"))
            .unwrap_or_default();
        println!(
            "{:<44} {:>10.3}  {:<10} {limit}: {}{later}",
            b.metric, value, result, b.what
        );
    }
    if let Some(prev) = previous {
        let mut header = false;
        for (metric, &value) in metrics {
            let Some(&old) = prev.get(metric) else { continue };
            // A zero baseline means that run measured nothing (e.g. no key reached the tab).
            if !compared(metric) || old == 0.0 {
                continue;
            }
            let worse = if higher_is_better(metric) {
                old - value
            } else {
                value - old
            };
            if worse > old.abs() * 0.10 && worse > noise_floor(metric) {
                if !header {
                    println!("\nregressions over 10% against the previous run:");
                    header = true;
                }
                println!("  {metric}: {old:.3} → {value:.3}");
                failures += 1;
            }
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics(pairs: &[(&str, f64)]) -> Metrics {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn budgets_fail_only_when_enforced() {
        let m = metrics(&[("cat_100mb_1tab_s", 3.0), ("scrollback_1m_rss_mb", 2000.0)]);
        assert_eq!(report(&m, None), 1);
    }

    #[test]
    fn regressions_need_ten_percent_and_more_than_noise() {
        let old = metrics(&[("a_p99_ms", 1.0), ("b_s", 2.0), ("parse_x_mb_s", 200.0)]);
        // 1.0 → 1.2 ms is 20% but under the 0.25 ms noise floor; 2.0 → 2.5 s fails;
        // throughput 200 → 170 MB/s fails (higher is better).
        let new = metrics(&[("a_p99_ms", 1.2), ("b_s", 2.5), ("parse_x_mb_s", 170.0)]);
        assert_eq!(report(&new, Some(&old)), 2);
    }

    #[test]
    fn idle_frames_and_empty_baselines_are_not_regressions() {
        let old = metrics(&[
            ("app_idle_fps", 1.8),
            ("app_x_key_to_paint_ms_p99", 0.0),
            ("app_y_stall_ms_p50", 0.4),
        ]);
        let new = metrics(&[
            ("app_idle_fps", 0.0),
            ("app_x_key_to_paint_ms_p99", 6.0),
            ("app_y_stall_ms_p50", 0.9),
        ]);
        assert_eq!(report(&new, Some(&old)), 0);
    }
}
