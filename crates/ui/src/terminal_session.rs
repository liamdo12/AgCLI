//! One tab's running terminal as a GPUI entity. It lives as long as the tab, whether
//! or not a view is showing it, so hidden tabs keep their process and scrollback.

use std::path::PathBuf;
use std::time::Duration;

use futures::channel::mpsc::UnboundedReceiver;
use futures::{FutureExt, StreamExt};
use gpui::{Context, EventEmitter, Task};
use term::{ShellEvent, ShellSpec, SpawnOptions, TermEvent, TermSize, TerminalCore};

use crate::settings::Settings;

/// Events other views react to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    TitleChanged,
    Bell,
    Exited(Option<i32>),
}

pub struct TerminalSession {
    core: TerminalCore,
    title: Option<String>,
    cwd: Option<PathBuf>,
    exit_code: Option<Option<i32>>,
    _events: Task<()>,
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
    pub fn start(cwd: Option<PathBuf>, settings: &Settings) -> std::io::Result<StartedShell> {
        let options = SpawnOptions {
            shell: ShellSpec::login(settings.shell.as_deref()),
            cwd: cwd.clone(),
            extra_env: Default::default(),
            scrollback_lines: settings.scrollback_lines,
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

        Self {
            core,
            title: None,
            cwd,
            exit_code: None,
            _events: events,
        }
    }

    fn handle_batch(&mut self, batch: Vec<TermEvent>, cx: &mut Context<Self>) {
        let mut repaint = false;
        for event in batch {
            match event {
                TermEvent::Wakeup => repaint |= self.core.take_dirty(),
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
                    if self.cwd.as_ref() != Some(&path) {
                        self.cwd = Some(path);
                        cx.emit(SessionEvent::TitleChanged);
                    }
                }
                TermEvent::Shell(_) => {}
                TermEvent::Exited(code) => {
                    tracing::info!(?code, "shell exited");
                    self.exit_code = Some(code);
                    cx.emit(SessionEvent::Exited(code));
                    repaint = true;
                }
            }
        }
        if repaint {
            cx.notify();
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
