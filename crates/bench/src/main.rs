//! AgCLI benchmark suite.
//!
//!   cargo xbench            # headless suite (no window)
//!   cargo xbench app        # in-app scenarios only (opens windows in front)
//!   cargo xbench all        # both
//!
//! Options: `--fixtures DIR` (default ~/Library/Caches/AgCLI/bench-fixtures),
//! `--seconds N` per app scenario (default 20), `--no-save`.
//!
//! Results go to `bench/results/<date>.json`. The run fails (exit 1) when a budget is
//! missed or a metric is more than 10% worse than the previous saved run.

mod budgets;
mod fixtures;
mod headless;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use headless::Metrics;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args
        .first()
        .map(String::as_str)
        .filter(|a| !a.starts_with("--"))
        .unwrap_or("headless");
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let fixtures_dir = value("--fixtures")
        .map(PathBuf::from)
        .unwrap_or_else(default_fixtures_dir);
    let seconds: u64 = value("--seconds").and_then(|s| s.parse().ok()).unwrap_or(20);
    let save = !args.iter().any(|a| a == "--no-save");

    println!("fixtures: {}", fixtures_dir.display());
    let fx = fixtures::Fixtures::ensure(&fixtures_dir).expect("cannot write fixtures");
    let mut metrics = Metrics::new();
    if matches!(mode, "headless" | "all") {
        headless::run_all(&fx, &mut metrics);
    }
    let mut skipped = 0;
    if matches!(mode, "app" | "all") {
        skipped = run_app(&fx, seconds, &mut metrics);
    }

    let results_dir = repo_root().join("bench/results");
    let previous = latest_result(&results_dir);
    let failures = budgets::report(&metrics, previous.as_ref().map(|(_, m)| m)) + skipped;
    if let Some((path, _)) = &previous {
        println!(
            "compared with the latest saved value of each metric (newest file: {})",
            path.display()
        );
    }
    if save {
        let path = results_dir.join(format!("{}.json", timestamp()));
        std::fs::create_dir_all(&results_dir).expect("results dir");
        let json = serde_json::to_string_pretty(&metrics).expect("json");
        std::fs::write(&path, json + "\n").expect("write results");
        println!("saved {}", path.display());
    }
    if failures > 0 {
        eprintln!("{failures} check(s) failed");
        std::process::exit(1);
    }
}

fn default_fixtures_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join("Library/Caches/AgCLI/bench-fixtures")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn timestamp() -> String {
    Command::new("date")
        .arg("+%Y-%m-%d-%H%M%S")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| "unknown".to_owned())
}

/// The baseline for the regression check: for each metric, its value in the newest saved
/// run that measured it (headless and app runs can be saved separately).
fn latest_result(dir: &Path) -> Option<(PathBuf, Metrics)> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    let newest = files.last()?.clone();
    let mut baseline = Metrics::new();
    for path in files.iter().rev() {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let Ok(metrics) = serde_json::from_slice::<Metrics>(&bytes) else {
            continue;
        };
        for (key, value) in metrics {
            baseline.entry(key).or_insert(value);
        }
    }
    Some((newest, baseline))
}

/// Builds the release app and runs each in-app scenario; each one opens a window,
/// measures for `seconds`, writes a report and quits.
/// Returns how many scenarios could not be measured (they count as failures).
fn run_app(fx: &fixtures::Fixtures, seconds: u64, out: &mut Metrics) -> usize {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "--release", "-p", "app", "--manifest-path"])
        .arg(repo_root().join("Cargo.toml"))
        .status()
        .expect("cargo build");
    assert!(status.success(), "building the app failed");
    let exe = std::env::current_exe()
        .expect("bench path")
        .with_file_name("vertical-tab-terminal");
    let replay = synthetic_replay(fx);

    let runs: Vec<(&str, Vec<String>)> = vec![
        ("stream4", vec!["--bench".into(), "stream4".into()]),
        (
            "stream4_max",
            vec!["--bench".into(), "stream4".into(), "--maximize".into()],
        ),
        ("latency", vec!["--bench".into(), "latency".into()]),
        (
            "replay",
            vec![
                "--bench".into(),
                "replay".into(),
                "--replay".into(),
                replay.display().to_string(),
            ],
        ),
        ("hover", vec!["--bench".into(), "hover".into()]),
        ("switch", vec!["--bench".into(), "switch".into()]),
        ("idle", vec!["--bench".into(), "idle".into()]),
    ];
    let mut skipped = 0;
    for (name, args) in runs {
        let Some(json) = run_scenario(&exe, name, &args, fx, seconds) else {
            skipped += 1;
            continue;
        };
        flatten(&format!("app_{name}"), &json, out);
        // Key-to-pixel: the paint finished, plus one refresh until the frame is on screen.
        if let (Some(paint), Some(refresh)) = (
            out.get(&format!("app_{name}_key_to_paint_ms_p99")).copied(),
            out.get("app_stream4_frame_interval_ms_p50").copied(),
        ) && json["key_to_paint_ms"]["n"].as_u64().unwrap_or(0) > 0
        {
            out.insert(format!("app_{name}_key_to_pixel_ms_p99"), paint + refresh);
        }
        let frames = json["frames"].as_f64().unwrap_or(0.0);
        let dropped = json["dropped_frames"].as_f64().unwrap_or(0.0);
        if frames > 0.0 {
            out.insert(format!("app_{name}_dropped_ratio"), dropped / frames);
        }
    }
    skipped
}

/// Runs one app scenario and returns its report. A run whose window never came to the
/// front is repeated once; if it still isn't in front, its numbers are not used.
fn run_scenario(
    exe: &Path,
    name: &str,
    args: &[String],
    fx: &fixtures::Fixtures,
    seconds: u64,
) -> Option<serde_json::Value> {
    for attempt in 1..=2 {
        println!("app scenario {name} ({seconds}s, the window comes to the front)…");
        let report = fx.dir.join(format!("report-{name}.json"));
        let _ = std::fs::remove_file(&report);
        let mut child = Command::new(exe)
            .args(args)
            .arg("--fixtures")
            .arg(&fx.dir)
            .arg("--out")
            .arg(&report)
            .arg("--seconds")
            .arg(seconds.to_string())
            .spawn()
            .expect("start the app");
        let deadline = Instant::now() + Duration::from_secs(seconds + 60);
        while child.try_wait().ok().flatten().is_none() {
            if Instant::now() > deadline {
                let _ = child.kill();
                eprintln!("  {name}: timed out");
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let Ok(bytes) = std::fs::read(&report) else {
            eprintln!("  {name}: no report");
            return None;
        };
        let json: serde_json::Value = serde_json::from_slice(&bytes).expect("report json");
        if json["window_active"].as_bool() == Some(false) {
            eprintln!(
                "  {name}: the window was not in front (attempt {attempt}); macOS keeps focus with the app you are using"
            );
            continue;
        }
        return Some(json);
    }
    eprintln!("  {name}: skipped, the window never came to the front");
    None
}

/// Flattens numbers in a report into `prefix_key_subkey` metrics.
fn flatten(prefix: &str, value: &serde_json::Value, out: &mut Metrics) {
    match value {
        serde_json::Value::Number(n) => {
            if let Some(v) = n.as_f64() {
                out.insert(prefix.to_owned(), v);
            }
        }
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                flatten(&format!("{prefix}_{k}"), v, out);
            }
        }
        _ => {}
    }
}

/// A replay fixture made from the synchronized-update TUI file until real Claude Code
/// recordings are added to `bench/fixtures/`.
fn synthetic_replay(fx: &fixtures::Fixtures) -> PathBuf {
    let real = repo_root().join("bench/fixtures");
    if let Some(path) = std::fs::read_dir(&real).ok().and_then(|d| {
        d.filter_map(|e| e.ok().map(|e| e.path()))
            .find(|p| p.extension().is_some_and(|e| e == "vttrec"))
    }) {
        return path;
    }
    let path = fx.dir.join("synthetic-sync-tui.vttrec");
    if !path.exists() {
        let header = term::record::RecordingHeader {
            cols: fixtures::COLS,
            rows: fixtures::ROWS,
            note: "synthetic sync-tui".into(),
        };
        let data = std::fs::read(&fx.sync_tui).expect("fixture");
        let mut rec = term::record::Recorder::create(&path, &header).expect("recording");
        for chunk in data.chunks(16 * 1024) {
            rec.record(chunk).expect("record");
        }
    }
    path
}
