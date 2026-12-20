//! Pure session model: groups, tabs, layout and the reducers that keep their
//! invariants. No GPUI dependency, so every rule is unit-testable without a window.
//!
//! Invariants of a [`Session`] (checked by [`Session::check`]):
//! - at least one tab, no duplicate ids;
//! - every tab's group exists, every group has at least one tab;
//! - tabs are in sidebar order: each group's tabs contiguous, in group order,
//!   followed by the ungrouped tabs;
//! - `1 <= layout.shown.len() <= 4`, shown tabs exist and are distinct,
//!   and `layout.focused` is one of them.

mod command;
mod groups;
mod ids;
mod layout;
mod persist;
mod session;
pub mod settings;
pub mod vttconfig;
mod window;

pub use command::{Command, Effect, ModelError};
pub use groups::{GroupSignals, TabDrop};
pub use ids::{GroupId, IdGen, TabId};
pub use layout::{Direction, Rect, panel_rects};
pub use persist::{LoadSource, Loaded, SessionFile, load_session_file, save_session_file};
pub use session::{Group, GroupColor, Layout, MAX_SHOWN, Session, SplitRatios, Tab, TabStatus};
