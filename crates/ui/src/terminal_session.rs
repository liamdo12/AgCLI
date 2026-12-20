//! One tab's running terminal as a GPUI entity. It lives as long as the tab, whether
//! or not a view is showing it, so hidden tabs keep their process and scrollback.

use std::path::PathBuf;
use std::time::Duration;

use futures::channel::mpsc::UnboundedReceiver;
use futures::{FutureExt, StreamExt};
use gpui::{Context, EventEmitter, Global, Task};
use term::program_status::{ProgramRecords, ProgramState};
use term::status::{Status, StatusInput, StatusMachine};
use term::{ShellEvent, ShellSpec, SpawnOptions, TermEvent, TermSize, TerminalCore};

use crate::settings::Settings;

/// Folder the shell integration scripts were installed in (set at startup).
#[derive(Clone, Debug, Default)]
pub struct IntegrationDir(pub Option<PathBuf>);

impl Global for IntegrationDir {}

/// Benchmark mode runs this program in every tab instead of the user's shell.
pub static BENCH_SHELL: std::sync::OnceLock<ShellSpec> = std::sync::OnceLock::new();

/// When `VTT_RECORD` names a folder, every new tab records its output there as a
/// `.vttrec` file (replay fixtures for the benchmarks). Off unless the variable is set.
fn record_path() -> Option<PathBuf> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let dir = PathBuf::from(std::env::var_os("VTT_RECORD")?);
    std::fs::create_dir_all(&dir).ok()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    Some(dir.join(format!("tab-{stamp}-{n}.vttrec")))
}

/// The grid's default cursor for a cursor-shape setting.
pub fn cursor_kind(shape: model::settings::CursorShape) -> term::snapshot::CursorKind {
    use model::settings::CursorShape;
    use term::snapshot::CursorKind;
    match shape {
        CursorShape::Block => CursorKind::Block,
        CursorShape::Bar => CursorKind::Beam,
        CursorShape::Underline => CursorKind::Underline,
    }
}

/// How often to check the foreground process (shells without integration) and the
/// working directory (shells that do not send OSC 7).
const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Events other views react to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    TitleChanged,
    Bell,
    StatusChanged(Status),
    Exited(Option<i32>),
    /// Claude Code came to the front or left it.
    ClaudeChanged(bool),
    /// A program (OSC 7501) started waiting on the user, or finished its work.
    ProgramAttention(ProgramAttention),
    /// The program asked for a desktop notification (OSC 9 / OSC 777).
    Notification {
        title: Option<String>,
        body: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgramAttention {
    /// `blocked`: e.g. a permission prompt. `msg` is the program's summary.
    NeedsYou {
        app: Option<String>,
        msg: Option<String>,
    },
    /// `working` → `done`.
    Finished { app: Option<String> },
}

pub struct TerminalSession {
    core: TerminalCore,
    title: Option<String>,
    cwd: Option<PathBuf>,
    exit_code: Option<Option<i32>>,
    status: StatusMachine,
    /// Claude Code is in front, and the foreground process group it was decided for.
    claude: bool,
    /// The last foreground process group inspected, and whether it was Claude Code.
    claude_process: Option<(i32, bool)>,
    /// Status reports from the program in front (OSC 7501); they replace the shell's
    /// status while present.
    program: ProgramRecords,
    /// The foreground process group when the program last reported. Its reports end
    /// when another group comes to the front (the program quit or was suspended). It
    /// may be the shell itself, e.g. after `exec claude`.
    program_pgid: Option<i32>,
    /// The status last reported to listeners (shell status combined with the program's).
    shown_status: Status,
    /// The shell reported its folder with OSC 7, so polling the cwd is not needed.
    osc7_seen: bool,
    /// When output last arrived (hover card "last output … ago").
    last_output: std::time::Instant,
    _events: Task<()>,
    _poll: Task<()>,
}

impl EventEmitter<SessionEvent> for TerminalSession {}

/// Most events handled in one batch before repainting (output floods).
const MAX_BATCH: usize = 100;
/// How long to keep collecting events after the first one before repainting.
const BATCH_WINDOW: Duration = Duration::from_millis(4);

/// A shell that has been started but not yet wrapped in an entity.
pub struct StartedShell {
    core: TerminalCore,
    events: UnboundedReceiver<TermEvent>,
    cwd: Option<PathBuf>,
}

impl TerminalSession {
    /// Starts the shell. Separate from [`TerminalSession::new`] so a failure to spawn
    /// can be reported instead of creating a broken tab.
    pub fn start(
        cwd: Option<PathBuf>,
        settings: &Settings,
        integration_dir: Option<&std::path::Path>,
    ) -> std::io::Result<StartedShell> {
        let mut shell = ShellSpec::login(settings.general.shell.as_deref());
        if !settings.general.login_shell {
            shell.args.clear();
        }
        let mut extra_env = std::collections::HashMap::new();
        let bench_shell = BENCH_SHELL.get();
        if let Some(bench) = bench_shell {
            shell = bench.clone();
        }
        if settings.advanced.shell_integration
            && bench_shell.is_none()
            && let Some(dir) = integration_dir
            && let Some(injection) = term::integration::prepare(&shell, dir, &|k| std::env::var(k).ok())
        {
            shell.args = injection.args;
            extra_env = injection.env;
        }
        if settings.advanced.term != "xterm-256color" {
            extra_env.insert("TERM".to_owned(), settings.advanced.term.clone());
        }
        let options = SpawnOptions {
            shell,
            cwd: cwd.clone(),
            extra_env,
            scrollback_lines: settings.advanced.scrollback.lines(),
            record_to: record_path(),
            cursor: cursor_kind(settings.appearance.cursor_shape),
        };
        let (tx, events) = futures::channel::mpsc::unbounded();
        let core = TerminalCore::spawn(options, TermSize::new(80, 24, 8, 20), tx)?;
        Ok(StartedShell { core, events, cwd })
    }

    pub fn new(started: StartedShell, cx: &mut Context<Self>) -> Self {
        let StartedShell {
            core,
            events: mut rx,
            cwd,
        } = started;
        let events = cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                // Handle the first event at once for low latency, then batch whatever
                // arrives in the next few milliseconds into the same repaint.
                let mut batch = vec![first];
                let mut timer = cx.background_executor().timer(BATCH_WINDOW).fuse();
                loop {
                    futures::select_biased! {
                        _ = timer => break,
                        next = rx.next() => match next {
                            Some(event) => {
                                batch.push(event);
                                if batch.len() >= MAX_BATCH { break; }
                            }
                            None => break,
                        },
                    }
                }
                if this
                    .update(cx, |session, cx| session.handle_batch(batch, cx))
                    .is_err()
                {
                    break;
                }
            }
        });

        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;
                if this.update(cx, |session, cx| session.poll(cx)).is_err() {
                    break;
                }
            }
        });

        Self {
            core,
            title: None,
            cwd,
            exit_code: None,
            status: StatusMachine::default(),
            claude: false,
            claude_process: None,
            program: ProgramRecords::default(),
            program_pgid: None,
            shown_status: Status::default(),
            osc7_seen: false,
            last_output: std::time::Instant::now(),
            _events: events,
            _poll: poll,
        }
    }

    fn handle_batch(&mut self, batch: Vec<TermEvent>, cx: &mut Context<Self>) {
        let _span = crate::diagnostics::span("session_events");
        let mut repaint = false;
        for event in batch {
            match event {
                TermEvent::Wakeup => {
                    self.last_output = std::time::Instant::now();
                    repaint |= self.core.take_dirty();
                }
                TermEvent::Bell => cx.emit(SessionEvent::Bell),
                TermEvent::Title(title) => {
                    self.title = Some(title);
                    cx.emit(SessionEvent::TitleChanged);
                }
                TermEvent::ResetTitle => {
                    self.title = None;
                    cx.emit(SessionEvent::TitleChanged);
                }
                TermEvent::ClipboardStore(text) => {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                }
                TermEvent::Shell(ShellEvent::Cwd(path)) => {
                    self.osc7_seen = true;
                    self.set_cwd(path, cx);
                }
                TermEvent::Shell(ShellEvent::PromptStart) => {
                    // A new prompt means the reporting program is gone.
                    self.program.clear();
                    self.feed(StatusInput::PromptStart, cx)
                }
                TermEvent::Shell(ShellEvent::Program(report)) => self.on_program_report(report, cx),
                TermEvent::Shell(ShellEvent::Notification { title, body }) => {
                    cx.emit(SessionEvent::Notification { title, body })
                }
                // Answered by the reader thread; never forwarded.
                TermEvent::Shell(ShellEvent::Query(_)) => {}
                TermEvent::Shell(ShellEvent::CommandStart) => self.feed(StatusInput::CommandStart, cx),
                TermEvent::Shell(ShellEvent::CommandFinished { exit_code }) => {
                    self.feed(StatusInput::CommandFinished(exit_code), cx)
                }
                TermEvent::Shell(ShellEvent::InputStart) => {}
                TermEvent::Exited(code) => {
                    tracing::info!(?code, "shell exited");
                    self.exit_code = Some(code);
                    self.program.clear();
                    self.feed(StatusInput::ShellExited(code), cx);
                    cx.emit(SessionEvent::Exited(code));
                    repaint = true;
                }
            }
        }
        if repaint {
            cx.notify();
        }
    }

    fn feed(&mut self, input: StatusInput, cx: &mut Context<Self>) {
        self.status.apply(input);
        self.publish_status(cx);
    }

    /// Emits `StatusChanged` if the shown status (shell + program) changed.
    fn publish_status(&mut self, cx: &mut Context<Self>) {
        let status = self.status();
        if status != self.shown_status {
            self.shown_status = status;
            cx.emit(SessionEvent::StatusChanged(status));
        }
    }

    fn on_program_report(&mut self, report: term::program_status::ProgramReport, cx: &mut Context<Self>) {
        if self.exit_code.is_some() {
            return;
        }
        let before = self.program.top().map(|r| r.state);
        self.program_pgid = self.core.foreground_pgid();
        if !self.program.apply(report) {
            return;
        }
        let top = self.program.top().cloned();
        let after = top.as_ref().map(|r| r.state);
        self.publish_status(cx);
        self.refresh_claude(cx);
        let Some(top) = top else { return };
        match (before, after) {
            (b, Some(ProgramState::Blocked)) if b != Some(ProgramState::Blocked) => {
                cx.emit(SessionEvent::ProgramAttention(ProgramAttention::NeedsYou {
                    app: top.app,
                    msg: top.msg,
                }))
            }
            (Some(ProgramState::Working), Some(ProgramState::Done)) => {
                cx.emit(SessionEvent::ProgramAttention(ProgramAttention::Finished {
                    app: top.app,
                }))
            }
            _ => {}
        }
    }

    fn set_cwd(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.cwd.as_ref() != Some(&path) {
            self.cwd = Some(path);
            cx.emit(SessionEvent::TitleChanged);
        }
    }

    /// Fallbacks for shells without integration: the foreground process decides
    /// Running, and the shell's folder is read from the process table.
    fn poll(&mut self, cx: &mut Context<Self>) {
        let _span = crate::diagnostics::span("session_poll");
        if self.exit_code.is_some() {
            return;
        }
        let running = self.core.has_foreground_job();
        if !self.status.is_integrated() {
            self.feed(StatusInput::ForegroundJob(running), cx);
        }
        // The reporting program left the front without a new prompt (shells without
        // integration, or a program that is the shell itself).
        if !self.program.is_empty() && self.core.foreground_pgid() != self.program_pgid {
            self.program.clear();
            self.publish_status(cx);
        }
        self.refresh_claude(cx);
        if !self.osc7_seen
            && let Some(cwd) = term::process::cwd(self.core.shell_pid() as i32)
        {
            self.set_cwd(cwd, cx);
        }
    }

    /// What the tab is doing: the program's own report (OSC 7501) when it sends one,
    /// else the shell's view (Running / Done / Error / Idle).
    pub fn status(&self) -> Status {
        term::status::with_program(self.status.status(), self.program.top())
    }

    /// True while a program in front reports its status (OSC 7501).
    pub fn program_reporting(&self) -> bool {
        !self.program.is_empty()
    }

    /// The program's latest summary (OSC 7501 `msg`), e.g. "approve Bash: …".
    pub fn program_message(&self) -> Option<&str> {
        self.program.top().and_then(|r| r.msg.as_deref())
    }

    /// Name of the program in front, if it is not the shell (e.g. `vim`).
    pub fn last_output(&self) -> std::time::Instant {
        self.last_output
    }

    pub fn foreground_program(&self) -> Option<String> {
        let pgid = self.core.foreground_pgid()?;
        if pgid == self.core.shell_pid() as i32 {
            return None;
        }
        let name = term::process::name(pgid);
        let args = term::process::args(pgid);
        term::process::display_name(name.as_deref(), args.as_deref())
    }

    /// True when Claude Code is the program in front, by its own reports or its process.
    pub fn is_claude(&self) -> bool {
        self.claude
    }

    /// Re-decides [`Self::is_claude`]. The process is only inspected when the
    /// foreground process group changed, so the 1 s poll stays one syscall per tab.
    fn refresh_claude(&mut self, cx: &mut Context<Self>) {
        let reported = self
            .program
            .top()
            .and_then(|r| r.app.as_deref())
            .is_some_and(|app| app == "claude-code");
        let pgid = self
            .core
            .foreground_pgid()
            .filter(|&p| p != self.core.shell_pid() as i32);
        let by_process = match (pgid, self.claude_process) {
            (None, _) => false,
            (Some(p), Some((checked, is_claude))) if p == checked => is_claude,
            (Some(p), _) => {
                let is_claude = self
                    .foreground_program()
                    .is_some_and(|name| term::process::is_claude(&name));
                self.claude_process = Some((p, is_claude));
                is_claude
            }
        };
        let claude = reported || by_process;
        if claude != self.claude {
            self.claude = claude;
            cx.emit(SessionEvent::ClaudeChanged(claude));
        }
    }

    pub fn core(&self) -> &TerminalCore {
        &self.core
    }

    /// Title set by the program (OSC 0/2), if any.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn cwd(&self) -> Option<&PathBuf> {
        self.cwd.as_ref()
    }

    /// `Some(code)` once the shell has exited.
    pub fn exit_code(&self) -> Option<Option<i32>> {
        self.exit_code
    }

    pub fn resize(&self, size: TermSize) {
        self.core.resize(size);
    }

    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        if self.exit_code.is_none() {
            self.core.write(bytes);
        }
    }
}
