//! One tab's terminal: the shell process on a PTY, the `alacritty_terminal` grid, and
//! the threads that move bytes between them.
//!
//! We do not use `alacritty_terminal`'s own event loop because it would swallow the
//! OSC 7 / OSC 133 sequences that drive tab status. Instead:
//! - a reader thread does blocking reads, scans OSC, feeds the parser and raises a
//!   single coalesced `Wakeup` until the UI has consumed it;
//! - a writer thread drains an input channel, so large pastes never block the UI;
//! - a waiter thread reaps the shell and reports its exit code.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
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

use crate::osc::{OscScanner, ShellEvent};
use crate::palette;
use crate::spawn::{SpawnOptions, base_env};

/// The grid type the UI locks to render and select.
pub type TerminalTerm = Term<EventProxy>;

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

/// A running shell attached to a terminal grid.
pub struct TerminalCore {
    term: Arc<FairMutex<TerminalTerm>>,
    pty: Mutex<Pty>,
    input: mpsc::Sender<Vec<u8>>,
    size: Arc<Mutex<TermSize>>,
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
        let pty = tty::new(&pty_options, size.window_size(), 0)?;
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

        let (input_tx, input_rx) = mpsc::channel::<Vec<u8>>();
        let shared_size = Arc::new(Mutex::new(size));
        let proxy = EventProxy {
            events: events.clone(),
            input: input_tx.clone(),
            size: shared_size.clone(),
        };
        let config = Config {
            scrolling_history: options.scrollback_lines,
            ..Config::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, proxy)));
        let dirty = Arc::new(AtomicBool::new(false));

        spawn_thread("pty-reader", {
            let term = term.clone();
            let dirty = dirty.clone();
            let events = events.clone();
            move || read_loop(reader, term, dirty, events)
        })?;
        spawn_thread("pty-writer", move || write_loop(writer, input_rx))?;
        spawn_thread("pty-waiter", move || {
            let code = wait_for_exit(shell_pid as libc::pid_t);
            let _ = events.unbounded_send(TermEvent::Exited(code));
        })?;

        Ok(Self {
            term,
            pty: Mutex::new(pty),
            input: input_tx,
            size: shared_size,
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

    /// Resizes the grid and the PTY (which sends SIGWINCH to the foreground job).
    pub fn resize(&self, size: TermSize) {
        {
            let mut current = self.size.lock().unwrap_or_else(|e| e.into_inner());
            if *current == size {
                return;
            }
            *current = size;
        }
        self.term.lock().resize(size);
        self.pty
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .on_resize(size.window_size());
    }

    /// Changes how many lines of scrollback the grid keeps.
    pub fn set_scrollback(&self, lines: usize) {
        let config = Config {
            scrolling_history: lines,
            ..Config::default()
        };
        self.term.lock().set_options(config);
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

fn spawn_thread(name: &str, f: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(f)
        .map(|_| ())
}

fn read_loop(
    mut reader: std::fs::File,
    term: Arc<FairMutex<TerminalTerm>>,
    dirty: Arc<AtomicBool>,
    events: UnboundedSender<TermEvent>,
) {
    let mut buf = vec![0u8; 64 * 1024];
    let mut parser: Processor<StdSyncHandler> = Processor::new();
    let mut scanner = OscScanner::default();
    let fd = reader.as_raw_fd();
    loop {
        // During a synchronized update (DEC 2026) the parser buffers output until the
        // program ends it or a timeout passes; wake up in time to flush it.
        if let Some(deadline) = parser.sync_timeout().sync_timeout() {
            let wait_ms = deadline.saturating_duration_since(Instant::now()).as_millis() as i32;
            if !poll_readable(fd, wait_ms) {
                parser.stop_sync(&mut *term.lock());
                mark_dirty(&dirty, &events);
                continue;
            }
        }
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            // EIO once the shell and everything holding the PTY have exited.
            Err(_) => break,
        };
        let bytes = &buf[..n];
        for event in scanner.scan(bytes) {
            let _ = events.unbounded_send(TermEvent::Shell(event));
        }
        parser.advance(&mut *term.lock(), bytes);
        mark_dirty(&dirty, &events);
    }
    mark_dirty(&dirty, &events);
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

fn write_loop(mut writer: std::fs::File, input: mpsc::Receiver<Vec<u8>>) {
    while let Ok(bytes) = input.recv() {
        if let Err(error) = writer.write_all(&bytes) {
            tracing::debug!(%error, "pty writer stopped");
            break;
        }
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
    fn resize_updates_grid_and_size() {
        let (core, _rx) = spawn_sh("sleep 1");
        core.resize(TermSize::new(100, 30, 8, 16));
        assert_eq!(core.size().cols, 100);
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
