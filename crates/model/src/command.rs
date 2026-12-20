//! Commands change a [`Session`] and return the side effects the UI must carry out.
//! Every command either succeeds and leaves all invariants intact, or returns an
//! error and leaves the session unchanged.

use std::path::PathBuf;

use crate::groups::TabDrop;
use crate::ids::{GroupId, IdGen, TabId};
use crate::layout::Direction;
use crate::session::{GroupColor, Session, SplitRatios, Tab, TabStatus};

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Open a new tab and show it in the focused panel. It goes right after `after` when
    /// given (and in the same group), otherwise at the end of `group` (or of the
    /// ungrouped tabs).
    NewTab {
        group: Option<GroupId>,
        cwd: PathBuf,
        after: Option<TabId>,
    },
    /// Change how many tabs may be on screen (1..=4); extra panels are taken off the
    /// screen, keeping the focused one.
    SetMaxShown(usize),
    /// Close a tab and stop its process. Closing the last tab closes the window.
    CloseTab(TabId),
    /// Clicking a tab: focus it if it is on screen, otherwise show it in the focused panel.
    Activate(TabId),
    SetTitle {
        tab: TabId,
        title: String,
    },
    SetCwd {
        tab: TabId,
        cwd: PathBuf,
    },
    SetStatus {
        tab: TabId,
        status: TabStatus,
    },
    /// Whether Claude Code is the program in front of the tab.
    SetClaude {
        tab: TabId,
        claude: bool,
    },
    /// The tab's bell rang. Marks it as Bell unless it is focused.
    Bell(TabId),
    /// Put existing tabs into a new group (default name and next free colour).
    NewGroup {
        tabs: Vec<TabId>,
        cwd: PathBuf,
    },
    /// Create a group with one new tab in `cwd` and show it.
    NewGroupWithTab {
        cwd: PathBuf,
    },
    RenameGroup {
        group: GroupId,
        name: String,
    },
    RecolorGroup {
        group: GroupId,
        color: GroupColor,
    },
    /// Folder that new tabs in the group open in.
    SetGroupCwd {
        group: GroupId,
        cwd: PathBuf,
    },
    SetGroupCollapsed {
        group: GroupId,
        collapsed: bool,
    },
    /// Dissolve the group; its tabs become the first ungrouped tabs.
    Ungroup(GroupId),
    /// Close every tab in the group.
    CloseGroup(GroupId),
    MoveTab {
        tab: TabId,
        to: TabDrop,
    },
    /// Move a group before another one (`None`: to the end of the groups).
    MoveGroup {
        group: GroupId,
        before: Option<GroupId>,
    },
    /// Show a tab in a new panel beside the focused one (`None`: the next hidden tab).
    ShowBeside(Option<TabId>),
    /// Take a tab off the screen; its process keeps running.
    HideFromScreen(TabId),
    /// Move focus to the neighbouring panel.
    FocusDirection(Direction),
    /// Resize the split panes.
    SetRatios(SplitRatios),
    /// Give a tab its own name (`None` restores the program title).
    RenameTab {
        tab: TabId,
        name: Option<String>,
    },
    /// Collapse or expand every group.
    SetAllGroupsCollapsed(bool),
    /// Move a group and its tabs to a new window.
    ExtractGroup(GroupId),
}

/// Work the UI does after a command.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Start a shell for a new tab.
    SpawnTab { tab: TabId, cwd: PathBuf },
    /// Stop a tab's process and drop its terminal.
    KillTab(TabId),
    /// The window's last tab was closed: close the window (the session is unchanged).
    CloseWindow,
    /// A group was created (the UI opens its menu so it can be named).
    GroupCreated(GroupId),
    /// Open a new window with this session; its tabs' terminals move there.
    OpenWindow(Box<Session>),
    /// Something worth saving changed.
    Persist,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelError {
    UnknownTab(TabId),
    UnknownGroup(GroupId),
    EmptyGroup,
    /// The window would be left without tabs.
    WouldEmptyWindow,
}

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownTab(id) => write!(f, "no tab {}", id.0),
            Self::UnknownGroup(id) => write!(f, "no group {}", id.0),
            Self::EmptyGroup => write!(f, "a group needs at least one tab"),
            Self::WouldEmptyWindow => write!(f, "the window needs at least one tab"),
        }
    }
}

impl std::error::Error for ModelError {}

impl Session {
    pub fn apply(&mut self, command: Command, ids: &mut IdGen) -> Result<Vec<Effect>, ModelError> {
        let effects = match command {
            Command::NewTab { group, cwd, after } => self.new_tab(group, cwd, after, ids)?,
            Command::SetMaxShown(n) => self.set_max_shown(n),
            Command::CloseTab(tab) => self.close_tab(tab)?,
            Command::Activate(tab) => self.activate(tab)?,
            Command::SetTitle { tab, title } => {
                let t = self.tab_mut(tab).ok_or(ModelError::UnknownTab(tab))?;
                if t.title == title {
                    return Ok(Vec::new());
                }
                t.title = title;
                vec![Effect::Persist]
            }
            Command::SetCwd { tab, cwd } => {
                let t = self.tab_mut(tab).ok_or(ModelError::UnknownTab(tab))?;
                if t.cwd == cwd {
                    return Ok(Vec::new());
                }
                t.cwd = cwd;
                vec![Effect::Persist]
            }
            Command::SetStatus { tab, status } => {
                let t = self.tab_mut(tab).ok_or(ModelError::UnknownTab(tab))?;
                // A bell stays visible until the tab is focused; remember what is under it.
                // Waiting on the user and errors outrank the bell and show at once.
                if t.status == TabStatus::Bell && status != TabStatus::Bell && !status.outranks_bell() {
                    t.status_under_bell = status;
                } else {
                    t.status = status;
                }
                Vec::new()
            }
            Command::SetClaude { tab, claude } => {
                self.tab_mut(tab).ok_or(ModelError::UnknownTab(tab))?.claude = claude;
                Vec::new()
            }
            Command::Bell(tab) => {
                let focused = self.layout.focused == tab;
                let t = self.tab_mut(tab).ok_or(ModelError::UnknownTab(tab))?;
                if !focused && t.status != TabStatus::Bell && !t.status.outranks_bell() {
                    t.status_under_bell = t.status;
                    t.status = TabStatus::Bell;
                }
                Vec::new()
            }
            Command::NewGroup { tabs, cwd } => self.new_group(&tabs, cwd, ids)?,
            Command::NewGroupWithTab { cwd } => self.new_group_with_tab(cwd, ids),
            Command::RenameGroup { group, name } => {
                self.group_mut(group)?.name = name.trim().to_owned();
                vec![Effect::Persist]
            }
            Command::RecolorGroup { group, color } => {
                self.group_mut(group)?.color = color;
                vec![Effect::Persist]
            }
            Command::SetGroupCwd { group, cwd } => {
                self.group_mut(group)?.cwd = cwd;
                vec![Effect::Persist]
            }
            Command::SetGroupCollapsed { group, collapsed } => {
                self.group_mut(group)?.collapsed = collapsed;
                vec![Effect::Persist]
            }
            Command::Ungroup(group) => self.ungroup(group)?,
            Command::CloseGroup(group) => self.close_group(group, ids)?,
            Command::MoveTab { tab, to } => self.move_tab(tab, to)?,
            Command::MoveGroup { group, before } => self.move_group(group, before)?,
            Command::ShowBeside(tab) => self.show_beside(tab)?,
            Command::HideFromScreen(tab) => self.hide_from_screen(tab)?,
            Command::FocusDirection(direction) => self.focus_direction(direction),
            Command::SetRatios(ratios) => self.set_ratios(ratios),
            Command::RenameTab { tab, name } => self.rename_tab(tab, name)?,
            Command::SetAllGroupsCollapsed(collapsed) => self.set_all_groups_collapsed(collapsed),
            Command::ExtractGroup(group) => self.extract_group(group)?,
        };
        debug_assert_eq!(self.check(), Ok(()), "invariant broken by a command");
        Ok(effects)
    }

    fn set_max_shown(&mut self, n: usize) -> Vec<Effect> {
        self.max_shown = n.clamp(1, crate::MAX_SHOWN);
        let focused = self.layout.focused;
        let mut changed = false;
        while self.layout.shown.len() > self.max_shown {
            // Take off the last panel that isn't focused.
            let Some(i) = self.layout.shown.iter().rposition(|t| *t != focused) else {
                break;
            };
            self.layout.shown.remove(i);
            changed = true;
        }
        if changed {
            vec![Effect::Persist]
        } else {
            Vec::new()
        }
    }

    fn new_tab(
        &mut self,
        group: Option<GroupId>,
        cwd: PathBuf,
        after: Option<TabId>,
        ids: &mut IdGen,
    ) -> Result<Vec<Effect>, ModelError> {
        if let Some(g) = group
            && self.group(g).is_none()
        {
            return Err(ModelError::UnknownGroup(g));
        }
        let id = ids.tab();
        // Right after `after` (same group only, so groups stay contiguous); otherwise the
        // last position of the group's block, or the very end for ungrouped tabs.
        let after_index = after
            .and_then(|a| self.tab_index(a))
            .filter(|&i| self.tabs[i].group == group);
        let index = match (after_index, group) {
            (Some(i), _) => i + 1,
            (None, Some(g)) => self
                .tabs
                .iter()
                .rposition(|t| t.group == Some(g))
                .map_or(self.tabs.len(), |i| i + 1),
            (None, None) => self.tabs.len(),
        };
        self.tabs.insert(
            index,
            Tab {
                id,
                group,
                title: String::new(),
                cwd: cwd.clone(),
                custom_title: None,
                status: TabStatus::Idle,
                status_under_bell: TabStatus::Idle,
                claude: false,
            },
        );
        self.replace_focused(id);
        Ok(vec![Effect::SpawnTab { tab: id, cwd }, Effect::Persist])
    }

    pub(crate) fn close_tab(&mut self, id: TabId) -> Result<Vec<Effect>, ModelError> {
        let index = self.tab_index(id).ok_or(ModelError::UnknownTab(id))?;
        if self.tabs.len() == 1 {
            return Ok(vec![Effect::CloseWindow]);
        }
        let slot = self.layout.shown.iter().position(|t| *t == id);
        self.tabs.remove(index);
        self.remove_empty_groups();
        if let Some(slot) = slot {
            // Prefer the neighbour in the sidebar that is not already on screen, so the
            // number of panels stays the same; otherwise drop the panel.
            let replacement = self
                .tabs
                .iter()
                .skip(index)
                .chain(self.tabs.iter().take(index).rev())
                .map(|t| t.id)
                .find(|t| !self.layout.shown.contains(t));
            match replacement {
                Some(next) => self.layout.shown[slot] = next,
                None => {
                    self.layout.shown.remove(slot);
                }
            }
            if self.layout.focused == id {
                let slot = slot.min(self.layout.shown.len() - 1);
                self.layout.focused = self.layout.shown[slot];
                self.clear_bell(self.layout.focused);
            }
        }
        Ok(vec![Effect::KillTab(id), Effect::Persist])
    }

    fn activate(&mut self, id: TabId) -> Result<Vec<Effect>, ModelError> {
        self.tab(id).ok_or(ModelError::UnknownTab(id))?;
        if self.layout.focused == id {
            return Ok(Vec::new());
        }
        if self.is_shown(id) {
            self.layout.focused = id;
            self.clear_bell(id);
        } else {
            self.replace_focused(id);
        }
        Ok(vec![Effect::Persist])
    }

    /// Puts `id` in the focused panel's slot and focuses it.
    /// Shows `id` in the focused panel and focuses it.
    pub(crate) fn show_in_focused_panel(&mut self, id: TabId) {
        self.replace_focused(id);
    }

    fn replace_focused(&mut self, id: TabId) {
        let slot = self
            .layout
            .shown
            .iter()
            .position(|t| *t == self.layout.focused)
            .unwrap_or(0);
        if let Some(existing) = self.layout.shown.iter().position(|t| *t == id) {
            self.layout.focused = self.layout.shown[existing];
        } else {
            self.layout.shown[slot] = id;
            self.layout.focused = id;
        }
        self.clear_bell(id);
    }

    pub(crate) fn clear_bell_of(&mut self, id: TabId) {
        self.clear_bell(id);
    }

    fn clear_bell(&mut self, id: TabId) {
        if let Some(tab) = self.tab_mut(id)
            && tab.status == TabStatus::Bell
        {
            tab.status = tab.status_under_bell;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Group, GroupColor, Layout, SplitRatios};

    fn session_with(n: usize) -> (Session, IdGen) {
        let mut ids = IdGen::default();
        let mut s = Session::new(&mut ids, "/home".into());
        for _ in 1..n {
            s.apply(
                Command::NewTab {
                    group: None,
                    cwd: "/home".into(),
                    after: None,
                },
                &mut ids,
            )
            .unwrap();
        }
        (s, ids)
    }

    fn ids_of(s: &Session) -> Vec<u64> {
        s.tabs.iter().map(|t| t.id.0).collect()
    }

    #[test]
    fn new_session_has_one_shown_focused_tab() {
        let (s, _) = session_with(1);
        assert_eq!(s.tabs.len(), 1);
        assert_eq!(s.layout.shown, vec![s.tabs[0].id]);
        assert_eq!(s.layout.focused, s.tabs[0].id);
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn new_tab_appends_replaces_focused_panel_and_spawns() {
        let (mut s, mut ids) = session_with(1);
        let effects = s
            .apply(
                Command::NewTab {
                    group: None,
                    cwd: "/tmp".into(),
                    after: None,
                },
                &mut ids,
            )
            .unwrap();
        let new = s.tabs[1].id;
        assert_eq!(
            effects,
            vec![
                Effect::SpawnTab {
                    tab: new,
                    cwd: "/tmp".into()
                },
                Effect::Persist
            ]
        );
        assert_eq!(s.layout.shown, vec![new], "the panel count stays the same");
        assert_eq!(s.layout.focused, new);
    }

    #[test]
    fn new_tab_in_a_group_goes_to_the_end_of_that_group() {
        let (mut s, mut ids) = session_with(3);
        let g = ids.group();
        s.groups.push(Group {
            id: g,
            name: "api".into(),
            color: GroupColor::Blue,
            cwd: "/api".into(),
            collapsed: false,
        });
        s.tabs[0].group = Some(g);
        s.tabs[1].group = Some(g);
        assert_eq!(s.check(), Ok(()));
        s.apply(
            Command::NewTab {
                group: Some(g),
                cwd: "/api".into(),
                after: None,
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(s.tabs[2].group, Some(g));
        assert_eq!(s.tabs[3].group, None);
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn new_tab_in_unknown_group_fails_without_change() {
        let (mut s, mut ids) = session_with(1);
        let before = s.clone();
        let err = s.apply(
            Command::NewTab {
                group: Some(GroupId(99)),
                cwd: "/".into(),
                after: None,
            },
            &mut ids,
        );
        assert_eq!(err, Err(ModelError::UnknownGroup(GroupId(99))));
        assert_eq!(s, before);
    }

    #[test]
    fn activate_hidden_tab_replaces_focused_panel() {
        let (mut s, mut ids) = session_with(3);
        let first = s.tabs[0].id;
        s.apply(Command::Activate(first), &mut ids).unwrap();
        assert_eq!(s.layout.shown, vec![first]);
        assert_eq!(s.layout.focused, first);
    }

    #[test]
    fn activate_shown_tab_only_moves_focus() {
        let (mut s, mut ids) = session_with(3);
        let (a, b) = (s.tabs[0].id, s.tabs[1].id);
        s.layout = Layout {
            shown: vec![a, b],
            focused: b,
            ratios: SplitRatios::default(),
        };
        s.apply(Command::Activate(a), &mut ids).unwrap();
        assert_eq!(s.layout.shown, vec![a, b]);
        assert_eq!(s.layout.focused, a);
    }

    #[test]
    fn close_focused_tab_shows_its_neighbour() {
        let (mut s, mut ids) = session_with(3);
        let (a, b, c) = (s.tabs[0].id, s.tabs[1].id, s.tabs[2].id);
        s.apply(Command::Activate(b), &mut ids).unwrap();
        let effects = s.apply(Command::CloseTab(b), &mut ids).unwrap();
        assert_eq!(effects, vec![Effect::KillTab(b), Effect::Persist]);
        assert_eq!(ids_of(&s), vec![a.0, c.0]);
        assert_eq!(s.layout.shown, vec![c], "next tab below takes the panel");
        assert_eq!(s.layout.focused, c);
    }

    #[test]
    fn close_last_tab_in_the_list_falls_back_to_previous() {
        let (mut s, mut ids) = session_with(3);
        let (b, c) = (s.tabs[1].id, s.tabs[2].id);
        assert_eq!(s.layout.focused, c);
        s.apply(Command::CloseTab(c), &mut ids).unwrap();
        assert_eq!(s.layout.focused, b);
    }

    #[test]
    fn close_hidden_tab_leaves_layout_alone() {
        let (mut s, mut ids) = session_with(3);
        let (a, c) = (s.tabs[0].id, s.tabs[2].id);
        s.apply(Command::CloseTab(a), &mut ids).unwrap();
        assert_eq!(s.layout.shown, vec![c]);
        assert_eq!(s.layout.focused, c);
    }

    #[test]
    fn close_shown_tab_drops_panel_when_every_other_tab_is_on_screen() {
        let (mut s, mut ids) = session_with(2);
        let (a, b) = (s.tabs[0].id, s.tabs[1].id);
        s.layout = Layout {
            shown: vec![a, b],
            focused: b,
            ratios: SplitRatios::default(),
        };
        s.apply(Command::CloseTab(b), &mut ids).unwrap();
        assert_eq!(s.layout.shown, vec![a]);
        assert_eq!(s.layout.focused, a);
    }

    #[test]
    fn closing_the_only_tab_closes_the_window_and_keeps_the_session() {
        let (mut s, mut ids) = session_with(1);
        let before = s.clone();
        let effects = s.apply(Command::CloseTab(s.tabs[0].id), &mut ids).unwrap();
        assert_eq!(effects, vec![Effect::CloseWindow]);
        assert_eq!(s, before);
    }

    #[test]
    fn closing_a_groups_last_tab_removes_the_group() {
        let (mut s, mut ids) = session_with(2);
        let g = ids.group();
        s.groups.push(Group {
            id: g,
            name: "x".into(),
            color: GroupColor::Red,
            cwd: "/".into(),
            collapsed: false,
        });
        s.tabs[0].group = Some(g);
        s.apply(Command::CloseTab(s.tabs[0].id), &mut ids).unwrap();
        assert!(s.groups.is_empty());
    }

    #[test]
    fn bell_marks_hidden_tabs_and_clears_on_focus() {
        let (mut s, mut ids) = session_with(2);
        let (a, b) = (s.tabs[0].id, s.tabs[1].id);
        s.apply(Command::Bell(b), &mut ids).unwrap();
        assert_eq!(
            s.tab(b).unwrap().status,
            TabStatus::Idle,
            "focused tab ignores the bell"
        );
        s.apply(Command::Bell(a), &mut ids).unwrap();
        assert_eq!(s.tab(a).unwrap().status, TabStatus::Bell);
        s.apply(Command::Activate(a), &mut ids).unwrap();
        assert_eq!(s.tab(a).unwrap().status, TabStatus::Idle);
    }

    #[test]
    fn errors_and_needs_you_outrank_the_bell() {
        for status in [
            TabStatus::Error { code: 2 },
            TabStatus::Failed,
            TabStatus::NeedsYou,
        ] {
            let (mut s, mut ids) = session_with(2);
            let hidden = s.tabs[0].id;
            let set = Command::SetStatus { tab: hidden, status };
            // The bell neither covers it nor hides it when it comes later.
            s.apply(set.clone(), &mut ids).unwrap();
            s.apply(Command::Bell(hidden), &mut ids).unwrap();
            assert_eq!(s.tab(hidden).unwrap().status, status);
            let idle = Command::SetStatus {
                tab: hidden,
                status: TabStatus::Idle,
            };
            s.apply(idle, &mut ids).unwrap();
            s.apply(Command::Bell(hidden), &mut ids).unwrap();
            assert_eq!(s.tab(hidden).unwrap().status, TabStatus::Bell);
            s.apply(set, &mut ids).unwrap();
            assert_eq!(s.tab(hidden).unwrap().status, status);
        }
    }

    #[test]
    fn title_and_cwd_changes_persist_only_when_different() {
        let (mut s, mut ids) = session_with(1);
        let t = s.tabs[0].id;
        assert_eq!(
            s.apply(
                Command::SetTitle {
                    tab: t,
                    title: "vim".into()
                },
                &mut ids
            )
            .unwrap(),
            vec![Effect::Persist]
        );
        assert!(
            s.apply(
                Command::SetTitle {
                    tab: t,
                    title: "vim".into()
                },
                &mut ids
            )
            .unwrap()
            .is_empty()
        );
        assert_eq!(
            s.apply(
                Command::SetCwd {
                    tab: t,
                    cwd: "/tmp".into()
                },
                &mut ids
            )
            .unwrap(),
            vec![Effect::Persist]
        );
        assert_eq!(s.tab(t).unwrap().cwd, PathBuf::from("/tmp"));
    }

    #[test]
    fn unknown_tab_is_an_error() {
        let (mut s, mut ids) = session_with(1);
        assert_eq!(
            s.apply(Command::Activate(TabId(42)), &mut ids),
            Err(ModelError::UnknownTab(TabId(42)))
        );
        assert_eq!(
            s.apply(Command::CloseTab(TabId(42)), &mut ids),
            Err(ModelError::UnknownTab(TabId(42)))
        );
    }

    /// Random command sequences never break an invariant.
    #[test]
    fn random_commands_keep_invariants() {
        let mut seed: u64 = 0x5eed;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let (mut s, mut ids) = session_with(1);
        for _ in 0..5_000 {
            let pick = |s: &Session, i: usize| s.tabs[i % s.tabs.len()].id;
            let command = match next(5) {
                0 => Command::NewTab {
                    group: None,
                    cwd: "/".into(),
                    after: None,
                },
                1 => Command::CloseTab(pick(&s, next(64))),
                2 => Command::Activate(pick(&s, next(64))),
                3 => Command::Bell(pick(&s, next(64))),
                _ => Command::SetTitle {
                    tab: pick(&s, next(64)),
                    title: format!("t{}", next(9)),
                },
            };
            s.apply(command, &mut ids).unwrap();
            assert_eq!(s.check(), Ok(()));
        }
    }

    #[test]
    fn repair_fixes_a_damaged_session() {
        let (mut s, mut ids) = session_with(3);
        let (a, b) = (s.tabs[0].id, s.tabs[1].id);
        let g = GroupId(77);
        s.groups.push(Group {
            id: g,
            name: "g".into(),
            color: GroupColor::Green,
            cwd: "/".into(),
            collapsed: false,
        });
        s.tabs[2].group = Some(g); // grouped tab after ungrouped ones: wrong order
        s.tabs.push(s.tabs[0].clone()); // duplicate
        s.tabs[1].group = Some(GroupId(500)); // missing group
        s.layout = Layout {
            shown: vec![a, a, b, TabId(999), a],
            focused: TabId(999),
            ratios: SplitRatios {
                columns: 3.0,
                left_rows: f32::NAN,
                right_rows: 0.4,
            },
        };
        assert!(s.check().is_err());
        assert!(s.repair(&mut ids, "/".into()));
        assert_eq!(s.check(), Ok(()));
        assert_eq!(s.tabs[0].group, Some(g), "group block comes first");
        assert_eq!(s.layout.shown, vec![a, b]);
        assert_eq!(s.layout.focused, a);
        assert_eq!(s.layout.ratios.columns, SplitRatios::MAX);
        assert_eq!(s.layout.ratios.left_rows, 0.5);
        assert!(!s.repair(&mut ids, "/".into()), "a valid session is left alone");
    }

    #[test]
    fn repair_creates_a_tab_for_an_empty_session() {
        let mut ids = IdGen::after(10);
        let mut s = Session {
            groups: Vec::new(),
            tabs: Vec::new(),
            layout: Layout {
                shown: Vec::new(),
                focused: TabId(3),
                ratios: SplitRatios::default(),
            },
            max_shown: crate::MAX_SHOWN,
        };
        s.repair(&mut ids, "/home".into());
        assert_eq!(s.check(), Ok(()));
        assert_eq!(s.tabs[0].id, TabId(11));
    }

    #[test]
    fn new_tab_can_go_right_after_the_focused_tab() {
        let (mut s, mut ids) = session_with(3);
        let first = s.tabs[0].id;
        s.apply(Command::Activate(first), &mut ids).unwrap();
        s.apply(
            Command::NewTab {
                group: None,
                cwd: "/tmp".into(),
                after: Some(first),
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(s.tabs.len(), 4);
        assert_eq!(
            s.tabs[1].cwd,
            std::path::PathBuf::from("/tmp"),
            "placed after the focused tab"
        );
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn lowering_max_shown_hides_extra_panels_but_keeps_focus() {
        let (mut s, mut ids) = session_with(4);
        while s.can_show_beside() {
            s.apply(Command::ShowBeside(None), &mut ids).unwrap();
        }
        assert_eq!(s.layout.shown.len(), 4);
        let focused = s.layout.focused;
        s.apply(Command::SetMaxShown(2), &mut ids).unwrap();
        assert_eq!(s.layout.shown.len(), 2);
        assert!(s.layout.shown.contains(&focused));
        assert!(!s.can_show_beside(), "the limit holds");
        s.apply(Command::SetMaxShown(9), &mut ids).unwrap();
        assert_eq!(s.max_shown, crate::MAX_SHOWN, "clamped");
        assert_eq!(s.check(), Ok(()));
    }
}

#[cfg(test)]
mod bell_tests {
    use super::*;

    #[test]
    fn clearing_a_bell_restores_the_status_it_covered() {
        let mut ids = IdGen::default();
        let mut s = Session::new(&mut ids, "/".into());
        s.apply(
            Command::NewTab {
                group: None,
                cwd: "/".into(),
                after: None,
            },
            &mut ids,
        )
        .unwrap();
        let hidden = s.tabs[0].id;
        s.apply(
            Command::SetStatus {
                tab: hidden,
                status: TabStatus::Done,
            },
            &mut ids,
        )
        .unwrap();
        s.apply(Command::Bell(hidden), &mut ids).unwrap();
        assert_eq!(s.tab(hidden).unwrap().status, TabStatus::Bell);
        // The command status changes while the bell is showing: remembered underneath.
        s.apply(
            Command::SetStatus {
                tab: hidden,
                status: TabStatus::Running,
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(s.tab(hidden).unwrap().status, TabStatus::Bell);
        s.apply(Command::Activate(hidden), &mut ids).unwrap();
        assert_eq!(s.tab(hidden).unwrap().status, TabStatus::Running);
    }
}
