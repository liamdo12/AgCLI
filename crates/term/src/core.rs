//! One tab's terminal: the shell process on a PTY, the `alacritty_terminal` grid, and
//! the threads that move bytes between them.
//!
//! We do not use `alacritty_terminal`'s own event loop because it would swallow the
//! OSC 7 / OSC 133 sequences that drive tab status. Instead:
//! - a reader thread does blocking reads, scans OSC, feeds the parser and raises a
//!   single coalesced `Wakeup` until the UI has consumed it;
//! - a writer thread drains an input channel, so large pastes never block the UI;
//! - a waiter thread reaps the shell and reports its exit code;
//! - a resizer thread applies size changes (reflowing a long history can take a while),
//!   so the UI thread never reflows.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use alacritty_terminal::event::{Event, EventListener, OnResize, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty::{self, Options, Pty, Shell};
use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler};
use futures::channel::mpsc::UnboundedSender;

use crate::osc::{OscScanner, Query, ShellEvent};
use crate::palette;
use crate::record::{Recorder, RecordingHeader};
use crate::spawn::{SpawnOptions, base_env};

/// The grid type the UI locks to render and select.
pub type TerminalTerm = Term<EventProxy>;

/// Serialises PTY spawns (see [`TerminalCore::spawn`]).
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

/// Hold this while starting any other child process, for the same reason as
/// [`TerminalCore::spawn`] holds it.
pub fn spawn_lock() -> std::sync::MutexGuard<'static, ()> {
    SPAWN_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Grid size in cells plus the cell size in pixels (reported to the PTY).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TermSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl TermSize {
    pub fn new(cols: u16, rows: u16, cell_width: u16, cell_height: u16) -> Self {
        Self {
            cols: cols.max(2),
            rows: rows.max(1),
            cell_width,
            cell_height,
        }
    }

    fn window_size(self) -> WindowSize {
        WindowSize {
            num_lines: self.rows,
            num_cols: self.cols,
            cell_width: self.cell_width,
            cell_height: self.cell_height,
        }
    }
}

impl Dimensions for TermSize {
    fn total_lines(&self) -> usize {
        self.rows as usize
    }
    fn screen_lines(&self) -> usize {
        self.rows as usize
    }
    fn columns(&self) -> usize {
        self.cols as usize
    }
}

/// Events delivered to the UI, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TermEvent {
    /// New output was parsed; the grid needs repainting.
    Wakeup,
    Bell,
    Title(String),
    ResetTitle,
    /// OSC 52 clipboard write from the program.
    ClipboardStore(String),
    Shell(ShellEvent),
    /// The shell exited. `None` if the status could not be read.
    Exited(Option<i32>),
}

/// Receives events from `alacritty_terminal` while the grid is locked. It must
/// never lock the grid itself.
pub struct EventProxy {
    events: UnboundedSender<TermEvent>,
    input: mpsc::Sender<Vec<u8>>,
    size: Arc<Mutex<TermSize>>,
}

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        let out = match event {
            Event::Bell => TermEvent::Bell,
            Event::Title(title) => TermEvent::Title(title),
            Event::ResetTitle => TermEvent::ResetTitle,
            Event::ClipboardStore(_, text) => TermEvent::ClipboardStore(text),
            // Replies the program asked for (device status, colour and size queries).
            Event::PtyWrite(text) => return self.write(text.into_bytes()),
            Event::ColorRequest(index, format) => {
                return self.write(format(palette::default_color(index)).into_bytes());
            }
            Event::TextAreaSizeRequest(format) => {
                let size = *self.size.lock().unwrap_or_else(|e| e.into_inner());
                return self.write(format(size.window_size()).into_bytes());
            }
            // Clipboard reads (OSC 52 query) are refused for privacy; other events are
            // either handled by our own loop (exit, wakeup) or not used.
            _ => return,
        };
        let _ = self.events.unbounded_send(out);
    }
}

impl EventProxy {
    fn write(&self, bytes: Vec<u8>) {
        let _ = self.input.send(bytes);
    }
}

/// Counters the diagnostics overlay and benchmarks read. Updated by the reader thread.
#[derive(Debug, Default)]
pub struct CoreStats {
    /// Bytes fed to the parser since the shell started.
    pub bytes_parsed: AtomicU64,
    /// Longest time one parse slice held the grid lock, in microseconds.
    pub max_lock_hold_us: AtomicU64,
    /// When set, the writer thread logs the moment each write reached the PTY
    /// (key-to-PTY latency in benchmarks).
    write_log: Mutex<Option<Vec<Instant>>>,
}

impl CoreStats {
    pub fn start_write_log(&self) {
        *self.write_log.lock().unwrap_or_else(|e| e.into_inner()) = Some(Vec::new());
    }

    /// Returns the logged write times and stops logging.
    pub fn take_write_log(&self) -> Vec<Instant> {
        self.write_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .unwrap_or_default()
    }

    fn log_write(&self) {
        if let Some(log) = self.write_log.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            log.push(Instant::now());
        }
    }
}

/// A running shell attached to a terminal grid.
pub struct TerminalCore {
    term: Arc<FairMutex<TerminalTerm>>,
    resize_tx: mpsc::Sender<TermSize>,
    stats: Arc<CoreStats>,
    input: mpsc::Sender<Vec<u8>>,
    size: Arc<Mutex<TermSize>>,
    grid_options: Arc<Mutex<GridOptions>>,
    dirty: Arc<AtomicBool>,
    shell_pid: u32,
    master_fd: RawFd,
}

impl TerminalCore {
    /// Starts the shell and its threads. Events arrive on `events` until the shell exits.
    pub fn spawn(
        options: SpawnOptions,
        size: TermSize,
        events: UnboundedSender<TermEvent>,
    ) -> io::Result<Self> {
        let mut env: HashMap<String, String> = base_env(std::env::var("LANG").ok().as_deref());
        env.extend(options.extra_env);
        let pty_options = Options {
            shell: Some(Shell::new(
                options.shell.program.clone(),
                options.shell.args.clone(),
            )),
            working_directory: options
                .cwd
                .filter(|p| p.is_dir())
                .or_else(|| std::env::var_os("HOME").map(Into::into)),
            drain_on_exit: true,
            env,
        };
        // One spawn at a time: on macOS, std creates the pipe it uses to detect a failed
        // exec without close-on-exec set atomically, so a shell forked at the same moment
        // by another thread can inherit it and keep it open, making this spawn wait forever.
        let pty = {
            let _guard = SPAWN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            tty::new(&pty_options, size.window_size(), 0)?
        };
        let shell_pid = pty.child().id();
        let master_fd = pty.file().as_raw_fd();
        // alacritty_terminal makes the master non-blocking for its own poll loop; our
        // reader and writer are dedicated blocking threads.
        // SAFETY: plain fcntl on a file descriptor we own for the lifetime of `pty`.
        unsafe {
            let flags = libc::fcntl(master_fd, libc::F_GETFL);
            libc::fcntl(master_fd, libc::F_SETFL, flags & !libc::O_NONBLOCK);
        }
        let reader = pty.file().try_clone()?;
        let writer = pty.file().try_clone()?;
        let recorder = match &options.record_to {
            Some(path) => {
                let header = RecordingHeader {
                    cols: size.cols,
                    rows: size.rows,
                    note: options.shell.program.clone(),
                };
                match Recorder::create(path, &header) {
                    Ok(r) => Some(r),
                    Err(error) => {
                        tracing::warn!(%error, path = %path.display(), "cannot record terminal output");
                        None
                    }
                }
            }
            None => None,
        };

        let (input_tx, input_rx) = mpsc::channel::<Vec<u8>>();
        let shared_size = Arc::new(Mutex::new(size));
        let proxy = EventProxy {
            events: events.clone(),
            input: input_tx.clone(),
            size: shared_size.clone(),
        };
        let config = grid_config(options.scrollback_lines, options.cursor);
        let grid_options = Arc::new(Mutex::new((options.scrollback_lines, options.cursor)));
        let term = Arc::new(FairMutex::new(Term::new(config, &size, proxy)));
        let dirty = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(CoreStats::default());

        spawn_thread("pty-reader", Priority::Initiated, {
            let reader = Reader {
                file: reader,
                term: term.clone(),
                dirty: dirty.clone(),
                events: events.clone(),
                stats: stats.clone(),
                recorder,
                replies: input_tx.clone(),
                size: shared_size.clone(),
                grid_options: grid_options.clone(),
            };
            move || reader.run()
        })?;
        let (resize_tx, resize_rx) = mpsc::channel::<TermSize>();
        spawn_thread("pty-resizer", Priority::Initiated, {
            let term = term.clone();
            let dirty = dirty.clone();
            let events = events.clone();
            move || resize_loop(pty, term, resize_rx, dirty, events)
        })?;
        spawn_thread("pty-writer", Priority::Interactive, {
            let stats = stats.clone();
            move || write_loop(writer, input_rx, stats)
        })?;
        spawn_thread("pty-waiter", Priority::Initiated, move || {
            let code = wait_for_exit(shell_pid as libc::pid_t);
            let _ = events.unbounded_send(TermEvent::Exited(code));
        })?;

        Ok(Self {
            term,
            resize_tx,
            stats,
            input: input_tx,
            size: shared_size,
            grid_options,
            dirty,
            shell_pid,
            master_fd,
        })
    }

    /// The grid. Lock it briefly: the reader thread needs it to make progress.
    pub fn term(&self) -> &Arc<FairMutex<TerminalTerm>> {
        &self.term
    }

    /// Queues bytes for the shell (typing, paste, mouse reports).
    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        let bytes = bytes.into();
        if !bytes.is_empty() {
            let _ = self.input.send(bytes);
        }
    }

    /// Resizes the grid and the PTY (which sends SIGWINCH to the foreground job). Returns at
    /// once: the resizer thread reflows the grid and raises a `Wakeup` when done. Requests
    /// that arrive while a reflow runs are merged, so only the latest size is applied.
    pub fn resize(&self, size: TermSize) {
        {
            let mut current = self.size.lock().unwrap_or_else(|e| e.into_inner());
            if *current == size {
                return;
            }
            *current = size;
        }
        let _ = self.resize_tx.send(size);
    }

    /// The last `lines` non-empty visible rows for a hover card, or `None` if the parser
    /// holds the grid right now (the caller keeps what it showed before).
    pub fn try_preview(&self, lines: usize, cols: usize) -> Option<Vec<crate::preview::PreviewLine>> {
        let term = self.term.try_lock_unfair()?;
        Some(crate::preview::preview_lines(&term, lines, cols))
    }

    pub fn stats(&self) -> &CoreStats {
        &self.stats
    }

    /// Applies settings that live in the grid: scrollback length and the cursor shape
    /// used until a program asks for another (DECSCUSR).
    pub fn configure(&self, scrollback: usize, cursor: crate::snapshot::CursorKind) {
        let mut term = self.term.lock();
        *self.grid_options.lock().unwrap_or_else(|e| e.into_inner()) = (scrollback, cursor);
        term.set_options(grid_config(scrollback, cursor));
    }

    pub fn size(&self) -> TermSize {
        *self.size.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Clears the "needs repaint" flag and returns whether it was set. The reader sends
    /// the next `Wakeup` only after this has been called.
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }

    pub fn shell_pid(&self) -> u32 {
        self.shell_pid
    }

    /// Process group currently in the foreground of the PTY (`tcgetpgrp`).
    pub fn foreground_pgid(&self) -> Option<i32> {
        // SAFETY: tcgetpgrp only reads from the descriptor, which `pty` keeps open.
        let pgid = unsafe { libc::tcgetpgrp(self.master_fd) };
        (pgid > 0).then_some(pgid)
    }

    /// True if a program other than the shell owns the terminal.
    pub fn has_foreground_job(&self) -> bool {
        self.foreground_pgid()
            .is_some_and(|pgid| pgid != self.shell_pid as i32)
    }
}

/// How urgent a thread's work is. macOS schedules by these classes: the UI thread runs
/// as user-interactive, so parsing a flood never takes CPU time away from drawing, while
/// typed bytes still go out at once.
#[derive(Clone, Copy)]
enum Priority {
    /// Typed input: as urgent as the UI.
    Interactive,
    /// Output parsing and reflow: just below the UI.
    Initiated,
}

fn grid_config(scrollback: usize, cursor: crate::snapshot::CursorKind) -> Config {
    use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle};
    let shape = match cursor {
        crate::snapshot::CursorKind::Block => CursorShape::Block,
        crate::snapshot::CursorKind::Beam => CursorShape::Beam,
        crate::snapshot::CursorKind::Underline => CursorShape::Underline,
    };
    Config {
        scrolling_history: scrollback,
        default_cursor_style: CursorStyle {
            shape,
            blinking: false,
        },
        kitty_keyboard: true,
        ..Config::default()
    }
}

fn spawn_thread(name: &str, priority: Priority, f: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            set_thread_priority(priority);
            f()
        })
        .map(|_| ())
}

fn set_thread_priority(priority: Priority) {
    #[cfg(target_os = "macos")]
    {
        let class = match priority {
            Priority::Interactive => libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE,
            Priority::Initiated => libc::qos_class_t::QOS_CLASS_USER_INITIATED,
        };
        // SAFETY: only changes the scheduling class of the calling thread.
        unsafe {
            libc::pthread_set_qos_class_self_np(class, 0);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = priority;
}

struct Reader {
    file: std::fs::File,
    term: Arc<FairMutex<TerminalTerm>>,
    dirty: Arc<AtomicBool>,
    events: UnboundedSender<TermEvent>,
    stats: Arc<CoreStats>,
    recorder: Option<Recorder>,
    /// Replies to queries the scanner answers (sent through the writer, in order with
    /// the parser's own replies).
    replies: mpsc::Sender<Vec<u8>>,
    size: Arc<Mutex<TermSize>>,
    grid_options: Arc<Mutex<GridOptions>>,
}

/// Scrollback length and default cursor, as last given to the grid.
type GridOptions = (usize, crate::snapshot::CursorKind);

/// `alacritty_terminal` panics when a program pushes kitty keyboard flags 4096 times
/// without popping them, so the stack is emptied before it gets that deep.
const MAX_KEYBOARD_PUSHES: usize = 3000;
/// Holds at most 2048 pushes (`CSI > u` is four bytes), which fit an emptied stack.
const GUARDED_CHUNK: usize = 8 * 1024;

/// Empties both screens' keyboard stacks but keeps the flags in use now. Changing the
/// `kitty_keyboard` option is the only way the library offers to do that.
fn empty_keyboard_stack(term: &mut TerminalTerm, (scrollback, cursor): GridOptions) {
    use alacritty_terminal::term::TermMode;
    use alacritty_terminal::vte::ansi::{Handler, KeyboardModes};
    let mut flags = KeyboardModes::NO_MODE;
    for (mode, flag) in [
        (
            TermMode::DISAMBIGUATE_ESC_CODES,
            KeyboardModes::DISAMBIGUATE_ESC_CODES,
        ),
        (TermMode::REPORT_EVENT_TYPES, KeyboardModes::REPORT_EVENT_TYPES),
        (
            TermMode::REPORT_ALTERNATE_KEYS,
            KeyboardModes::REPORT_ALTERNATE_KEYS,
        ),
        (
            TermMode::REPORT_ALL_KEYS_AS_ESC,
            KeyboardModes::REPORT_ALL_KEYS_AS_ESC,
        ),
        (
            TermMode::REPORT_ASSOCIATED_TEXT,
            KeyboardModes::REPORT_ASSOCIATED_TEXT,
        ),
    ] {
        if term.mode().contains(mode) {
            flags |= flag;
        }
    }
    let config = grid_config(scrollback, cursor);
    term.set_options(Config {
        kitty_keyboard: false,
        ..config.clone()
    });
    term.set_options(config);
    if flags != KeyboardModes::NO_MODE {
        term.push_keyboard_mode(flags);
    }
}

impl Reader {
    fn answer(&self, query: Query) {
        let reply = match query {
            Query::ProgramStatus => crate::program_status::QUERY_REPLY.to_vec(),
            Query::Version => format!("\x1bP>|AgCLI {}\x1b\\", env!("CARGO_PKG_VERSION")).into_bytes(),
            Query::CellSize => {
                let size = *self.size.lock().unwrap_or_else(|e| e.into_inner());
                format!("\x1b[6;{};{}t", size.cell_height, size.cell_width).into_bytes()
            }
        };
        let _ = self.replies.send(reply);
    }

    /// Reads until the PTY closes. Each read (at most 64 KB, usually about 1 KB on macOS)
    /// is parsed under one short lock, so the UI never waits more than about a millisecond.
    fn run(mut self) {
        let mut buf = vec![0u8; 64 * 1024];
        let mut parser: Processor<StdSyncHandler> = Processor::new();
        let mut scanner = OscScanner::default();
        let mut keyboard_pushes = 0;
        let fd = self.file.as_raw_fd();
        loop {
            // During a synchronized update (DEC 2026) the parser buffers output until the
            // program ends it or a timeout passes; wake up in time to flush it.
            if let Some(deadline) = parser.sync_timeout().sync_timeout() {
                let wait_ms = deadline.saturating_duration_since(Instant::now()).as_millis() as i32;
                if !poll_readable(fd, wait_ms) {
                    parser.stop_sync(&mut *self.term.lock());
                    mark_dirty(&self.dirty, &self.events);
                    continue;
                }
            }
            let n = match self.file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                // EIO once the shell and everything holding the PTY have exited.
                Err(_) => break,
            };
            let bytes = &buf[..n];
            if let Some(recorder) = &mut self.recorder
                && recorder.record(bytes).is_err()
            {
                self.recorder = None;
            }
            // Scanned before parsing, so a reply to `OSC 7501 ; ?` is written before the
            // parser answers the DA1 the program sends right after it.
            for event in scanner.scan(bytes) {
                match event {
                    ShellEvent::Query(query) => self.answer(query),
                    event => {
                        let _ = self.events.unbounded_send(TermEvent::Shell(event));
                    }
                }
            }
            let new_pushes = scanner.take_keyboard_pushes();
            keyboard_pushes += new_pushes;
            {
                let mut term = self.term.lock();
                let start = Instant::now();
                if new_pushes > 0 && keyboard_pushes > MAX_KEYBOARD_PUSHES {
                    let options = *self.grid_options.lock().unwrap_or_else(|e| e.into_inner());
                    for chunk in bytes.chunks(GUARDED_CHUNK) {
                        // A synchronized update may be holding back pushes already counted.
                        if parser.sync_timeout().sync_timeout().is_some() {
                            parser.stop_sync(&mut *term);
                        }
                        empty_keyboard_stack(&mut term, options);
                        parser.advance(&mut *term, chunk);
                    }
                    keyboard_pushes = new_pushes.min(GUARDED_CHUNK / 4);
                } else {
                    parser.advance(&mut *term, bytes);
                }
                let held = start.elapsed().as_micros() as u64;
                self.stats.max_lock_hold_us.fetch_max(held, Ordering::Relaxed);
            }
            self.stats.bytes_parsed.fetch_add(n as u64, Ordering::Relaxed);
            mark_dirty(&self.dirty, &self.events);
        }
        if let Some(recorder) = &mut self.recorder {
            let _ = recorder.flush();
        }
        mark_dirty(&self.dirty, &self.events);
    }
}

fn resize_loop(
    pty: Pty,
    term: Arc<FairMutex<TerminalTerm>>,
    requests: mpsc::Receiver<TermSize>,
    dirty: Arc<AtomicBool>,
    events: UnboundedSender<TermEvent>,
) {
    let mut pty = pty;
    while let Ok(mut size) = requests.recv() {
        while let Ok(newer) = requests.try_recv() {
            size = newer;
        }
        term.lock().resize(size);
        pty.on_resize(size.window_size());
        mark_dirty(&dirty, &events);
    }
}

fn mark_dirty(dirty: &AtomicBool, events: &UnboundedSender<TermEvent>) {
    if !dirty.swap(true, Ordering::AcqRel) {
        let _ = events.unbounded_send(TermEvent::Wakeup);
    }
}

fn poll_readable(fd: RawFd, timeout_ms: i32) -> bool {
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid pollfd for the duration of the call.
    let r = unsafe { libc::poll(&mut pfd, 1, timeout_ms.max(0)) };
    r != 0
}

fn write_loop(mut writer: std::fs::File, input: mpsc::Receiver<Vec<u8>>, stats: Arc<CoreStats>) {
    while let Ok(bytes) = input.recv() {
        if let Err(error) = writer.write_all(&bytes) {
            tracing::debug!(%error, "pty writer stopped");
            break;
        }
        stats.log_write();
    }
}

/// Blocks until the shell exits. Signals are reported as `128 + signal`, like shells do.
fn wait_for_exit(pid: libc::pid_t) -> Option<i32> {
    let mut status = 0;
    loop {
        // SAFETY: waitpid writes the status into our local.
        let r = unsafe { libc::waitpid(pid, &mut status, 0) };
        if r == pid {
            break;
        }
        if r == -1 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return None;
    }
    if libc::WIFEXITED(status) {
        Some(libc::WEXITSTATUS(status))
    } else if libc::WIFSIGNALED(status) {
        Some(128 + libc::WTERMSIG(status))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spawn::ShellSpec;
    use std::time::Duration;

    fn collect_until_exit(
        rx: &mut futures::channel::mpsc::UnboundedReceiver<TermEvent>,
        timeout: Duration,
    ) -> Vec<TermEvent> {
        let start = Instant::now();
        let mut out = Vec::new();
        while start.elapsed() < timeout {
            match rx.try_recv() {
                Ok(event) => {
                    let done = matches!(event, TermEvent::Exited(_));
                    out.push(event);
                    if done {
                        break;
                    }
                }
                Err(futures::channel::mpsc::TryRecvError::Closed) => break,
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        out
    }

    /// Runs a non-login `/bin/sh` so the test does not depend on the user's dotfiles.
    fn spawn_sh(script: &str) -> (TerminalCore, futures::channel::mpsc::UnboundedReceiver<TermEvent>) {
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let options = SpawnOptions {
            shell: ShellSpec {
                program: "/bin/sh".into(),
                args: vec!["-c".into(), script.into()],
            },
            cwd: Some(std::env::temp_dir()),
            extra_env: HashMap::new(),
            scrollback_lines: 100,
            record_to: None,
            cursor: crate::snapshot::CursorKind::Block,
        };
        let core = TerminalCore::spawn(options, TermSize::new(40, 10, 8, 16), tx).expect("spawn");
        (core, rx)
    }

    #[test]
    fn reports_exit_code_osc_and_bell() {
        let (core, mut rx) = spawn_sh("printf '\\033]133;D;7\\007\\007hello'; sleep 0.2; exit 3");
        let events = collect_until_exit(&mut rx, Duration::from_secs(10));
        assert!(events.contains(&TermEvent::Shell(ShellEvent::CommandFinished {
            exit_code: Some(7)
        })));
        assert!(events.contains(&TermEvent::Bell));
        assert!(events.contains(&TermEvent::Wakeup));
        assert_eq!(events.last(), Some(&TermEvent::Exited(Some(3))));
        let term = core.term().lock();
        let row = &term.grid()[alacritty_terminal::index::Line(0)];
        let text: String = (0..5)
            .map(|c| row[alacritty_terminal::index::Column(c)].c)
            .collect();
        assert_eq!(text, "hello");
    }

    #[test]
    fn answers_device_status_queries() {
        // The program asks for the cursor position and echoes back what it reads.
        let (_core, mut rx) = spawn_sh(
            "stty raw -echo; printf '\\033[6n'; r=$(dd bs=6 count=1 2>/dev/null); stty sane; \
             case \"$r\" in *R*) exit 0;; *) exit 1;; esac",
        );
        let events = collect_until_exit(&mut rx, Duration::from_secs(10));
        assert_eq!(events.last(), Some(&TermEvent::Exited(Some(0))));
    }

    #[test]
    fn answers_program_status_version_and_cell_size_before_da1() {
        // Claude Code sends `OSC 7501 ; ?` then DA1 and treats a DA1 reply that arrives
        // first as "not supported", so the order of the replies matters.
        let expected = [
            crate::program_status::QUERY_REPLY.to_vec(),
            format!("\x1bP>|AgCLI {}\x1b\\", env!("CARGO_PKG_VERSION")).into_bytes(),
            b"\x1b[6;16;8t".to_vec(),
            b"\x1b[?6c".to_vec(),
        ]
        .concat();
        let out = tempfile::NamedTempFile::new().unwrap();
        let script = format!(
            "stty raw -echo; printf '\\033]7501;?\\007\\033[>0q\\033[16t\\033[c'; \
             dd bs=1 count={} of='{}' 2>/dev/null; stty sane; exit 0",
            expected.len(),
            out.path().display()
        );
        let (_core, mut rx) = spawn_sh(&script);
        let events = collect_until_exit(&mut rx, Duration::from_secs(10));
        assert_eq!(events.last(), Some(&TermEvent::Exited(Some(0))));
        let got = std::fs::read(out.path()).unwrap();
        assert_eq!(String::from_utf8_lossy(&got), String::from_utf8_lossy(&expected));
        // Queries are answered by the reader and never reach the UI.
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, TermEvent::Shell(ShellEvent::Query(_))))
        );
    }

    #[test]
    fn endless_keyboard_mode_pushes_do_not_stop_the_tab() {
        use alacritty_terminal::index::{Column, Line};
        use alacritty_terminal::term::TermMode;
        // Plainly, on the alternate screen, and held back by a synchronized update.
        for (before, after) in [
            ("", ""),
            ("\\033[?1049h", "\\033[?1049l"),
            ("\\033[?2026h", "\\033[?2026l"),
        ] {
            let (core, mut rx) = spawn_sh(&format!(
                "printf '{before}'; yes \"$(printf '\\033[>5u')\" | head -n 20000 | tr -d '\\n'; \
                 printf '{after}\\033[>5uafter'; exit 0"
            ));
            let events = collect_until_exit(&mut rx, Duration::from_secs(10));
            assert_eq!(events.last(), Some(&TermEvent::Exited(Some(0))));
            let term = core.term().lock();
            let row: String = (0..5).map(|c| term.grid()[Line(0)][Column(c)].c).collect();
            assert_eq!(row, "after", "{before:?}");
            assert!(term.mode().contains(TermMode::DISAMBIGUATE_ESC_CODES));
        }
    }

    #[test]
    fn forwards_program_status_reports() {
        let (_core, mut rx) =
            spawn_sh("printf '\\033]7501;state=blocked:app=claude-code:kind=permission\\007'; sleep 0.2");
        let events = collect_until_exit(&mut rx, Duration::from_secs(10));
        assert!(events.iter().any(|e| matches!(
            e,
            TermEvent::Shell(ShellEvent::Program(r))
                if r.state == crate::program_status::ProgramState::Blocked
        )));
    }

    #[test]
    fn resize_updates_grid_and_size() {
        let (core, _rx) = spawn_sh("sleep 1");
        core.resize(TermSize::new(100, 30, 8, 16));
        assert_eq!(core.size().cols, 100);
        // The grid is reflowed on the resizer thread.
        let start = Instant::now();
        while core.term().lock().columns() != 100 && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(core.term().lock().columns(), 100);
        assert_eq!(core.term().lock().screen_lines(), 30);
    }

    #[test]
    fn typed_input_reaches_the_shell() {
        let (core, mut rx) = spawn_sh("read line; [ \"$line\" = ping ] && exit 5; exit 1");
        core.write(b"ping\r".to_vec());
        let events = collect_until_exit(&mut rx, Duration::from_secs(10));
        assert_eq!(events.last(), Some(&TermEvent::Exited(Some(5))));
    }
}
