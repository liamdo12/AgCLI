//! AgCLI: application entry point (fonts, keymap, menus, windows).

use std::borrow::Cow;
use std::collections::HashMap;

use gpui::App;
use ui::assets::Assets;
use ui::store::{SessionStore, data_dir, home_dir};
use ui::terminal_session::IntegrationDir;
use ui::{
    OpenSettings, Quit, ToggleDiagnostics, ToggleSecureKeyboardEntry, diagnostics, keymap, menus, notify,
    settings_watch, windows,
};

/// What the command line asked for.
enum Mode {
    /// Normal app: restore the saved windows.
    App,
    /// `--bench <scenario> …`: run a benchmark window, write a report, quit.
    Bench(ui::bench::BenchOptions),
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = play_recording(&args) {
        std::process::exit(code);
    }
    let mode = match parse_bench(&args) {
        Ok(mode) => mode,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    if let Mode::Bench(_) = mode {
        // A throwaway data folder: the benchmark never touches the user's session.
        let dir = std::env::temp_dir().join(format!("agcli-bench-{}", std::process::id()));
        // SAFETY: set before any other thread starts.
        unsafe {
            std::env::set_var("VTT_DATA_DIR", &dir);
            std::env::set_var("VTT_NO_UPDATE_CHECK", "1");
        }
    }
    init_logging();

    // Double-clicking a .vttconfig file in Finder: the paths arrive here (possibly before
    // the first window exists) and are previewed as an import once a window is up.
    let (opened_tx, mut opened_rx) = futures::channel::mpsc::unbounded::<std::path::PathBuf>();
    let app = gpui_platform::application().with_assets(Assets);
    app.on_open_urls(move |urls| {
        for url in urls {
            if let Some(path) = url.strip_prefix("file://") {
                let path = std::path::PathBuf::from(percent_decode(path));
                if path.extension().is_some_and(|e| e == "vttconfig") {
                    let _ = opened_tx.unbounded_send(path);
                }
            }
        }
    });
    app.run(move |cx: &mut App| {
            cx.spawn(async move |cx| {
                use futures::StreamExt;
                while let Some(path) = opened_rx.next().await {
                    // Give a just-launched app time to open its window.
                    cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
                    cx.update(|cx| {
                        if let Some(ws) = ui::windows::workspaces(cx).into_iter().next() {
                            let window = cx.windows().into_iter().find(|w| w.downcast::<ui::workspace::Workspace>().is_some());
                            if let Some(window) = window {
                                let _ = window.update(cx, |_, window, cx| {
                                    window.activate_window();
                                    ws.update(cx, |ws, cx| ws.preview_import(path.clone(), window, cx));
                                });
                            }
                        }
                    });
                }
            })
            .detach();
            if let Err(error) = load_fonts(cx) {
                tracing::error!(%error, "failed to load bundled fonts");
            }
            let data = data_dir();
            let mut phase = std::time::Instant::now();
            let mut phases: Vec<(&str, f64)> = Vec::new();
            let mut mark = |name: &'static str| {
                phases.push((name, phase.elapsed().as_secs_f64() * 1e3));
                phase = std::time::Instant::now();
            };
            // VTT_DIAGNOSTICS_AT_LAUNCH=1: record frames, stalls and work spans from the
            // first frame and log them after 5 s (to study start-up cost).
            if std::env::var_os("VTT_DIAGNOSTICS_AT_LAUNCH").is_some() {
                diagnostics::set_enabled(true);
                diagnostics::start_stall_monitor(cx);
                cx.spawn(async |cx| {
                    cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                    let samples = diagnostics::take_samples();
                    let spans = diagnostics::take_spans();
                    let worst = samples.stall_ms.iter().cloned().fold(0.0, f64::max);
                    let first: Vec<String> = samples.frame_work_ms.iter().take(5).map(|m| format!("{m:.1}")).collect();
                    tracing::info!(worst_stall_ms = worst, first_frames_ms = ?first, %spans, "launch diagnostics");
                    cx.update(|_| diagnostics::set_enabled(false));
                })
                .detach();
            }
            mark("before settings");
            settings_watch::init(&data, cx);
            ui::appearance::apply(cx);
            ui::updates::check_in_background(&data, cx);
            let (mut store, mut sessions) = SessionStore::load(data.clone(), home_dir());
            mark("settings, theme, session load");
            if cx.global::<ui::settings::Settings>().general.on_launch == model::settings::OnLaunch::NewTab {
                sessions = vec![model::Session::new(&mut store.ids, home_dir())];
            }
            cx.set_global(store);
            mark("on-launch choice");
            // Shell integration scripts live next to the session; shells start without
            // integration if they cannot be written.
            let integration = data.join("shell-integration");
            let installed = match term::integration::install(&integration) {
                Ok(()) => Some(integration),
                Err(error) => {
                    tracing::warn!(%error, "shell integration not installed");
                    None
                }
            };
            cx.set_global(IntegrationDir(installed));
            mark("shell integration install");
            cx.on_system_notification_response(notify::handle_response);

            let bindings = keymap::load(Some(&data), cx);
            cx.bind_keys(bindings);
            mark("keymap");
            cx.on_action(|_: &Quit, cx| windows::quit(cx));
            cx.on_action(|_: &OpenSettings, cx| settings_watch::open_settings_file(cx));
            cx.on_action(|_: &ToggleDiagnostics, cx| diagnostics::toggle(cx));
            cx.on_action(|_: &ToggleSecureKeyboardEntry, cx| windows::toggle_secure_keyboard_entry(cx));
            cx.on_app_quit(|cx| {
                windows::release_secure_keyboard_entry(cx);
                SessionStore::save_for_quit(cx);
                async {}
            })
            .detach();
            cx.set_menus(menus::app_menus(cx));
            mark("actions+menus");
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            match mode {
                Mode::App => {
                    for session in sessions {
                        windows::open_workspace_window(session, HashMap::new(), cx);
                    }
                    cx.activate(true);
                    mark("windows");
                }
                Mode::Bench(options) => ui::bench::run(options, cx),
            }
            drop(mark);
            if std::env::var_os("VTT_DIAGNOSTICS_AT_LAUNCH").is_some() {
                let list: Vec<String> = phases.iter().map(|(n, ms)| format!("{n} {ms:.1}ms")).collect();
                tracing::info!(phases = %list.join(", "), "start-up phases");
            }
        });
}

/// `%20` → space in a file URL path.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `--play <file.vttrec> [--speed max|1]` writes a recording to stdout (used by the replay
/// benchmark inside a tab) and returns the exit code.
fn play_recording(args: &[String]) -> Option<i32> {
    let path = flag(args, "--play")?;
    let realtime = flag(args, "--speed").as_deref() == Some("1");
    let (_, chunks) = match term::record::read(std::path::Path::new(&path)) {
        Ok(recording) => recording,
        Err(error) => {
            eprintln!("cannot read {path}: {error}");
            return Some(1);
        }
    };
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    for chunk in chunks {
        if realtime {
            std::thread::sleep(chunk.delay);
        }
        if out.write_all(&chunk.bytes).is_err() {
            return Some(0);
        }
    }
    let _ = out.flush();
    Some(0)
}

fn parse_bench(args: &[String]) -> Result<Mode, String> {
    let Some(scenario) = flag(args, "--bench") else {
        return Ok(Mode::App);
    };
    let usage = "usage: --bench stream4|latency|idle|replay --fixtures DIR --out FILE \
                 [--seconds N] [--maximize] [--replay FILE.vttrec]";
    let replay = flag(args, "--replay").map(Into::into);
    let scenario = ui::bench::Scenario::parse(&scenario, replay).ok_or(usage)?;
    let fixtures = flag(args, "--fixtures").ok_or(usage)?.into();
    let out = flag(args, "--out").ok_or(usage)?.into();
    let seconds = flag(args, "--seconds")
        .map(|s| s.parse::<u64>().map_err(|_| usage.to_owned()))
        .transpose()?
        .unwrap_or(20);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(Mode::Bench(ui::bench::BenchOptions {
        scenario,
        seconds,
        maximize: args.iter().any(|a| a == "--maximize"),
        fixtures,
        out,
        exe,
    }))
}

fn flag(args: &[String], name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1).cloned()
}

fn load_fonts(cx: &App) -> anyhow::Result<()> {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!(
            "../../../assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../assets/fonts/jetbrains-mono/JetBrainsMono-Bold.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../assets/fonts/jetbrains-mono/JetBrainsMono-Italic.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../assets/fonts/jetbrains-mono/JetBrainsMono-BoldItalic.ttf"
        )),
        Cow::Borrowed(include_bytes!("../../../assets/fonts/inter/Inter-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../../assets/fonts/inter/Inter-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../../../assets/fonts/inter/Inter-SemiBold.ttf")),
    ];
    cx.text_system().add_fonts(fonts)
}

/// Logs to stderr and to `~/Library/Logs/VerticalTabTerminal/vtt.log`, and records
/// panics there before the process ends.
fn init_logging() {
    use std::sync::Mutex;
    use tracing_subscriber::Layer as _;
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::util::SubscriberInitExt as _;

    let filter = || tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    let log_file = std::env::var_os("HOME")
        .map(|home| std::path::PathBuf::from(home).join("Library/Logs/VerticalTabTerminal"))
        .and_then(|dir| std::fs::create_dir_all(&dir).ok().map(|_| dir.join("vtt.log")))
        .and_then(|path| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()
        });
    let file_layer = log_file.map(|file| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(Mutex::new(file))
            .with_filter(filter())
    });
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_filter(filter()))
        .with(file_layer)
        .init();

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(%info, "panic");
        default_hook(info);
    }));
}
