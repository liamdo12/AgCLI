//! Terminal backend: PTY process, `alacritty_terminal` grid, our own reader loop with
//! OSC 7 / OSC 133 scanning, input encoding and grid snapshots for rendering.
//! No GPUI dependency.

mod core;
pub mod input;
pub mod integration;
pub mod links;
pub mod osc;
pub mod palette;
pub mod preview;
pub mod process;
pub mod program_status;
pub mod record;
pub mod snapshot;
pub mod spawn;
pub mod status;

pub use crate::core::{CoreStats, TermEvent, TermSize, TerminalCore, TerminalTerm, spawn_lock};
pub use osc::ShellEvent;
pub use spawn::{ShellSpec, SpawnOptions};

/// Re-export so the UI can use grid types (points, selection, scroll) without
/// depending on `alacritty_terminal` directly.
pub use alacritty_terminal;
