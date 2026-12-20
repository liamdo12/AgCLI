use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ids::{GroupId, IdGen, TabId};

/// At most this many tabs are on screen at once.
pub const MAX_SHOWN: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GroupColor {
    #[default]
    Blue,
    Cyan,
    Green,
    Orange,
    Red,
    Pink,
    Purple,
    Grey,
}

impl GroupColor {
    pub const ALL: [GroupColor; 8] = [
        Self::Blue,
        Self::Cyan,
        Self::Green,
        Self::Orange,
        Self::Red,
        Self::Pink,
        Self::Purple,
        Self::Grey,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    pub color: GroupColor,
    /// Folder new tabs in this group open in.
    pub cwd: PathBuf,
    #[serde(default)]
    pub collapsed: bool,
}

/// What a tab is doing, shown by its sidebar icon. Not persisted: restored tabs start Idle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabStatus {
    Running,
    #[default]
    Idle,
    Done,
    Error {
        code: i32,
    },
    Bell,
    /// A program is waiting on the user (OSC 7501 `blocked`).
    NeedsYou,
    /// A program reported an error without an exit code (OSC 7501 `error`).
    Failed,
}

impl TabStatus {
    /// Whether the status shows even when the tab's bell has rung.
    pub fn outranks_bell(self) -> bool {
        matches!(self, Self::NeedsYou | Self::Error { .. } | Self::Failed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    pub id: TabId,
    #[serde(default)]
    pub group: Option<GroupId>,
    /// Title set by the program (OSC 0/2) or derived from the folder.
    pub title: String,
    pub cwd: PathBuf,
    /// Name the user gave the tab; shown instead of `title` when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_title: Option<String>,
    #[serde(skip)]
    pub status: TabStatus,
    /// The status a bell is covering; shown again when the bell is cleared.
    #[serde(skip)]
    pub status_under_bell: TabStatus,
    /// Claude Code is the program in front (shown as a badge).
    #[serde(skip)]
    pub claude: bool,
}

impl Tab {
    /// The name shown in the sidebar and headers: the user's name, else the program's
    /// title, else an empty string (callers fall back to the folder).
    pub fn display_name(&self) -> &str {
        self.custom_title.as_deref().unwrap_or(&self.title)
    }
}

/// Sizes of the split panes as fractions of the tab area.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplitRatios {
    /// Width of the left column.
    pub columns: f32,
    /// Height of the top panel in the left column (4-tab layout).
    pub left_rows: f32,
    /// Height of the top panel in the right column (3- and 4-tab layouts).
    pub right_rows: f32,
}

impl SplitRatios {
    pub const MIN: f32 = 0.15;
    pub const MAX: f32 = 0.85;

    pub(crate) fn clamped(self) -> Self {
        let c = |v: f32| {
            if v.is_finite() {
                v.clamp(Self::MIN, Self::MAX)
            } else {
                0.5
            }
        };
        Self {
            columns: c(self.columns),
            left_rows: c(self.left_rows),
            right_rows: c(self.right_rows),
        }
    }
}

impl Default for SplitRatios {
    fn default() -> Self {
        Self {
            columns: 0.5,
            left_rows: 0.5,
            right_rows: 0.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    /// Tabs on screen, in slot order (1..=4).
    pub shown: Vec<TabId>,
    pub focused: TabId,
    #[serde(default)]
    pub ratios: SplitRatios,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub groups: Vec<Group>,
    /// Sidebar order.
    pub tabs: Vec<Tab>,
    pub layout: Layout,
    /// Most tabs on screen (Settings › Tabs & groups, 1..=MAX_SHOWN). A setting, so it is
    /// not saved with the session.
    #[serde(skip, default = "default_max_shown")]
    pub max_shown: usize,
}

fn default_max_shown() -> usize {
    MAX_SHOWN
}

impl Session {
    /// A session with one ungrouped tab in `cwd`.
    pub fn new(ids: &mut IdGen, cwd: PathBuf) -> Self {
        let id = ids.tab();
        Self {
            groups: Vec::new(),
            tabs: vec![Tab {
                id,
                group: None,
                title: String::new(),
                cwd,
                custom_title: None,
                status: TabStatus::Idle,
                status_under_bell: TabStatus::Idle,
                claude: false,
            }],
            layout: Layout {
                shown: vec![id],
                focused: id,
                ratios: SplitRatios::default(),
            },
            max_shown: MAX_SHOWN,
        }
    }

    /// The same session with fresh tab and group ids (for a session read from a file,
    /// whose ids may clash with tabs that already exist). Running state is cleared.
    pub fn with_new_ids(&self, ids: &mut IdGen) -> Session {
        use std::collections::HashMap;
        let tab_map: HashMap<TabId, TabId> = self.tabs.iter().map(|t| (t.id, ids.tab())).collect();
        let group_map: HashMap<GroupId, GroupId> = self.groups.iter().map(|g| (g.id, ids.group())).collect();
        let mut out = self.clone();
        for g in &mut out.groups {
            g.id = group_map[&g.id];
        }
        for t in &mut out.tabs {
            t.id = tab_map[&t.id];
            t.group = t.group.and_then(|g| group_map.get(&g).copied());
            t.status = TabStatus::Idle;
            t.status_under_bell = TabStatus::Idle;
            t.claude = false;
        }
        out.layout.shown = out
            .layout
            .shown
            .iter()
            .filter_map(|t| tab_map.get(t).copied())
            .collect();
        out.layout.focused = tab_map
            .get(&self.layout.focused)
            .copied()
            .unwrap_or(out.tabs[0].id);
        out
    }

    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn tab_index(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    pub fn focused_tab(&self) -> &Tab {
        self.tab(self.layout.focused).unwrap_or(&self.tabs[0])
    }

    pub fn is_shown(&self, id: TabId) -> bool {
        self.layout.shown.contains(&id)
    }

    /// Largest id used by any tab or group (for [`IdGen::after`]).
    pub fn max_id(&self) -> u64 {
        let tabs = self.tabs.iter().map(|t| t.id.0);
        let groups = self.groups.iter().map(|g| g.id.0);
        tabs.chain(groups).max().unwrap_or(0)
    }

    /// Describes the first broken invariant, if any.
    pub fn check(&self) -> Result<(), String> {
        if self.tabs.is_empty() {
            return Err("no tabs".into());
        }
        let mut seen = std::collections::HashSet::new();
        for tab in &self.tabs {
            if !seen.insert(tab.id) {
                return Err(format!("duplicate tab {:?}", tab.id));
            }
            if let Some(g) = tab.group
                && self.group(g).is_none()
            {
                return Err(format!("tab {:?} in missing group {g:?}", tab.id));
            }
        }
        for group in &self.groups {
            if !self.tabs.iter().any(|t| t.group == Some(group.id)) {
                return Err(format!("empty group {:?}", group.id));
            }
        }
        if self.tabs != self.sidebar_ordered(self.tabs.clone()) {
            return Err("tabs are not in group order".into());
        }
        let shown = &self.layout.shown;
        if shown.is_empty() || shown.len() > MAX_SHOWN {
            return Err(format!("{} tabs shown", shown.len()));
        }
        let distinct: std::collections::HashSet<_> = shown.iter().collect();
        if distinct.len() != shown.len() || shown.iter().any(|id| self.tab(*id).is_none()) {
            return Err("shown tabs are missing or repeated".into());
        }
        if !shown.contains(&self.layout.focused) {
            return Err("focused tab is not shown".into());
        }
        Ok(())
    }

    /// Fixes any broken invariant (used after loading a file). Returns true if
    /// something had to change.
    pub fn repair(&mut self, ids: &mut IdGen, default_cwd: PathBuf) -> bool {
        let before = self.clone();
        let mut seen = std::collections::HashSet::new();
        self.tabs.retain(|t| seen.insert(t.id));
        let mut seen_groups = std::collections::HashSet::new();
        self.groups.retain(|g| seen_groups.insert(g.id));
        let group_ids: Vec<GroupId> = self.groups.iter().map(|g| g.id).collect();
        for tab in &mut self.tabs {
            if tab.group.is_some_and(|g| !group_ids.contains(&g)) {
                tab.group = None;
            }
        }
        let tabs = std::mem::take(&mut self.tabs);
        self.tabs = self.sidebar_ordered(tabs);
        self.remove_empty_groups();
        if self.tabs.is_empty() {
            let fresh = Session::new(ids, default_cwd);
            self.tabs = fresh.tabs;
            self.layout.shown.clear();
        }
        let mut shown_seen = std::collections::HashSet::new();
        let existing: Vec<TabId> = self.tabs.iter().map(|t| t.id).collect();
        self.layout
            .shown
            .retain(|id| existing.contains(id) && shown_seen.insert(*id));
        self.layout.shown.truncate(MAX_SHOWN);
        if self.layout.shown.is_empty() {
            let first = if existing.contains(&self.layout.focused) {
                self.layout.focused
            } else {
                existing[0]
            };
            self.layout.shown.push(first);
        }
        if !self.layout.shown.contains(&self.layout.focused) {
            self.layout.focused = self.layout.shown[0];
        }
        self.layout.ratios = self.layout.ratios.clamped();
        *self != before
    }

    /// Stable sort into sidebar order: groups in group order, then ungrouped tabs.
    pub(crate) fn sidebar_ordered(&self, mut tabs: Vec<Tab>) -> Vec<Tab> {
        let rank = |tab: &Tab| match tab.group {
            Some(g) => self.groups.iter().position(|x| x.id == g).unwrap_or(usize::MAX),
            None => usize::MAX,
        };
        tabs.sort_by_key(rank);
        tabs
    }

    pub(crate) fn remove_empty_groups(&mut self) {
        let tabs = &self.tabs;
        self.groups.retain(|g| tabs.iter().any(|t| t.group == Some(g.id)));
    }
}

#[cfg(test)]
mod new_id_tests {
    use super::*;

    #[test]
    fn new_ids_keep_the_shape() {
        let mut ids = IdGen::default();
        let mut s = Session::new(&mut ids, "/a".into());
        s.apply(crate::Command::NewGroupWithTab { cwd: "/b".into() }, &mut ids)
            .unwrap();
        let mut other = IdGen::after(1000);
        let fresh = s.with_new_ids(&mut other);
        assert_eq!(fresh.check(), Ok(()));
        assert!(fresh.tabs.iter().all(|t| t.id.0 > 1000));
        assert_eq!(fresh.tabs.len(), s.tabs.len());
        assert!(fresh.tabs.iter().any(|t| t.group == Some(fresh.groups[0].id)));
    }
}
