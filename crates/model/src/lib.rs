//! Pure session model: groups, tabs, layout and the reducers that keep their
//! invariants. No GPUI dependency, so every rule is unit-testable without a window.

mod ids;

pub use ids::{GroupId, TabId};
