//! Group operations and tab moves. Called through [`crate::Command`]; each keeps the
//! session invariants (contiguous groups, no empty groups, valid layout).

use std::path::PathBuf;

use crate::command::{Effect, ModelError};
use crate::ids::{GroupId, IdGen, TabId};
use crate::session::{Group, GroupColor, Session, Tab, TabStatus};

/// Where a dragged tab is dropped in the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabDrop {
    /// Just above this tab, joining its group (or ungrouped).
    Before(TabId),
    /// Just below this tab, joining its group (or ungrouped).
    After(TabId),
    /// At the end of this group.
    IntoGroup(GroupId),
    /// First of the ungrouped tabs.
    UngroupedStart,
    /// Last of the ungrouped tabs.
    UngroupedEnd,
}

/// What a group header shows while the group is collapsed, so attention bubbles up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GroupSignals {
    pub tabs: usize,
    pub bell: bool,
    pub error: bool,
    pub running: bool,
    /// A program in the group is waiting on the user.
    pub needs_you: bool,
}

impl Session {
    pub fn group_tabs(&self, group: GroupId) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(move |t| t.group == Some(group))
    }

    pub fn group_signals(&self, group: GroupId) -> GroupSignals {
        self.group_tabs(group)
            .fold(GroupSignals::default(), |mut s, tab| {
                s.tabs += 1;
                match tab.status {
                    TabStatus::Bell => s.bell = true,
                    TabStatus::Error { .. } | TabStatus::Failed => s.error = true,
                    TabStatus::Running => s.running = true,
                    TabStatus::NeedsYou => s.needs_you = true,
                    TabStatus::Idle | TabStatus::Done => {}
                }
                s
            })
    }

    /// First colour not used by another group, cycling when all eight are taken.
    pub fn next_group_color(&self) -> GroupColor {
        GroupColor::ALL
            .into_iter()
            .find(|c| !self.groups.iter().any(|g| g.color == *c))
            .unwrap_or(GroupColor::ALL[self.groups.len() % GroupColor::ALL.len()])
    }

    fn default_group_name(&self) -> String {
        let mut n = self.groups.len() + 1;
        while self.groups.iter().any(|g| g.name == format!("Group {n}")) {
            n += 1;
        }
        format!("Group {n}")
    }

    pub(crate) fn group_mut(&mut self, id: GroupId) -> Result<&mut Group, ModelError> {
        self.groups
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or(ModelError::UnknownGroup(id))
    }

    /// Creates a group (after the existing ones) holding `tabs`, in sidebar order.
    pub(crate) fn new_group(
        &mut self,
        tabs: &[TabId],
        cwd: PathBuf,
        ids: &mut IdGen,
    ) -> Result<Vec<Effect>, ModelError> {
        if tabs.is_empty() {
            return Err(ModelError::EmptyGroup);
        }
        for tab in tabs {
            self.tab(*tab).ok_or(ModelError::UnknownTab(*tab))?;
        }
        let id = ids.group();
        let group = Group {
            id,
            name: self.default_group_name(),
            color: self.next_group_color(),
            cwd,
            collapsed: false,
        };
        self.groups.push(group);
        for tab in &mut self.tabs {
            if tabs.contains(&tab.id) {
                tab.group = Some(id);
            }
        }
        // Taking the last tab out of another group dissolves that group.
        self.remove_empty_groups();
        self.reorder();
        Ok(vec![Effect::GroupCreated(id), Effect::Persist])
    }

    /// Creates a group with one new tab in `cwd`, shown in the focused panel.
    pub(crate) fn new_group_with_tab(&mut self, cwd: PathBuf, ids: &mut IdGen) -> Vec<Effect> {
        let tab = ids.tab();
        self.tabs.push(Tab {
            id: tab,
            group: None,
            title: String::new(),
            cwd: cwd.clone(),
            custom_title: None,
            status: TabStatus::Idle,
            status_under_bell: TabStatus::Idle,
            claude: false,
        });
        let mut effects = self.new_group(&[tab], cwd.clone(), ids).unwrap_or_default();
        self.show_in_focused_panel(tab);
        effects.insert(0, Effect::SpawnTab { tab, cwd });
        effects
    }

    pub(crate) fn ungroup(&mut self, group: GroupId) -> Result<Vec<Effect>, ModelError> {
        self.group(group).ok_or(ModelError::UnknownGroup(group))?;
        // The group's tabs become the first ungrouped tabs, in their current order.
        let (members, rest): (Vec<Tab>, Vec<Tab>) = std::mem::take(&mut self.tabs)
            .into_iter()
            .partition(|t| t.group == Some(group));
        let first_ungrouped = rest.iter().position(|t| t.group.is_none()).unwrap_or(rest.len());
        let mut tabs = rest;
        for (i, mut tab) in members.into_iter().enumerate() {
            tab.group = None;
            tabs.insert(first_ungrouped + i, tab);
        }
        self.tabs = tabs;
        self.groups.retain(|g| g.id != group);
        Ok(vec![Effect::Persist])
    }

    /// Closes every tab of the group. If that would leave the window empty, a new
    /// ungrouped tab opens in the group's folder first.
    pub(crate) fn close_group(&mut self, group: GroupId, ids: &mut IdGen) -> Result<Vec<Effect>, ModelError> {
        let cwd = self
            .group(group)
            .ok_or(ModelError::UnknownGroup(group))?
            .cwd
            .clone();
        let members: Vec<TabId> = self.group_tabs(group).map(|t| t.id).collect();
        let mut effects = Vec::new();
        if members.len() == self.tabs.len() {
            let tab = ids.tab();
            self.tabs.push(Tab {
                id: tab,
                group: None,
                title: String::new(),
                cwd: cwd.clone(),
                custom_title: None,
                status: TabStatus::Idle,
                status_under_bell: TabStatus::Idle,
                claude: false,
            });
            effects.push(Effect::SpawnTab { tab, cwd });
        }
        for tab in members {
            effects.extend(self.close_tab(tab)?.into_iter().filter(|e| *e != Effect::Persist));
        }
        effects.push(Effect::Persist);
        Ok(effects)
    }

    pub(crate) fn move_tab(&mut self, tab: TabId, target: TabDrop) -> Result<Vec<Effect>, ModelError> {
        let index = self.tab_index(tab).ok_or(ModelError::UnknownTab(tab))?;
        let (anchor, offset, group) = match target {
            TabDrop::Before(t) | TabDrop::After(t) if t == tab => return Ok(Vec::new()),
            TabDrop::Before(t) => (Some(t), 0, self.tab(t).ok_or(ModelError::UnknownTab(t))?.group),
            TabDrop::After(t) => (Some(t), 1, self.tab(t).ok_or(ModelError::UnknownTab(t))?.group),
            TabDrop::IntoGroup(g) => {
                self.group(g).ok_or(ModelError::UnknownGroup(g))?;
                (None, 0, Some(g))
            }
            TabDrop::UngroupedStart | TabDrop::UngroupedEnd => (None, 0, None),
        };
        let mut moving = self.tabs.remove(index);
        moving.group = group;
        let position = match (anchor, target) {
            (Some(t), _) => self.tab_index(t).map_or(self.tabs.len(), |i| i + offset),
            (None, TabDrop::UngroupedStart) => 0,
            _ => self.tabs.len(),
        };
        self.tabs.insert(position, moving);
        // Sorting by group order is stable, so the drop position within the target
        // group (or the ungrouped tabs) is kept.
        self.reorder();
        self.remove_empty_groups();
        Ok(vec![Effect::Persist])
    }

    pub(crate) fn move_group(
        &mut self,
        group: GroupId,
        before: Option<GroupId>,
    ) -> Result<Vec<Effect>, ModelError> {
        let index = self
            .groups
            .iter()
            .position(|g| g.id == group)
            .ok_or(ModelError::UnknownGroup(group))?;
        if before == Some(group) {
            return Ok(Vec::new());
        }
        if let Some(b) = before {
            self.group(b).ok_or(ModelError::UnknownGroup(b))?;
        }
        let moving = self.groups.remove(index);
        let position = before
            .and_then(|b| self.groups.iter().position(|g| g.id == b))
            .unwrap_or(self.groups.len());
        self.groups.insert(position, moving);
        self.reorder();
        Ok(vec![Effect::Persist])
    }

    fn reorder(&mut self) {
        let tabs = std::mem::take(&mut self.tabs);
        self.tabs = self.sidebar_ordered(tabs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::session::{Layout, SplitRatios};

    /// Five ungrouped tabs; the last one is focused.
    fn five() -> (Session, IdGen, Vec<TabId>) {
        let mut ids = IdGen::default();
        let mut s = Session::new(&mut ids, "/h".into());
        for _ in 0..4 {
            s.apply(
                Command::NewTab {
                    group: None,
                    cwd: "/h".into(),
                    after: None,
                },
                &mut ids,
            )
            .unwrap();
        }
        let t = s.tabs.iter().map(|t| t.id).collect();
        (s, ids, t)
    }

    fn order(s: &Session) -> Vec<(u64, Option<u64>)> {
        s.tabs.iter().map(|t| (t.id.0, t.group.map(|g| g.0))).collect()
    }

    fn group_from(s: &mut Session, ids: &mut IdGen, tabs: &[TabId]) -> GroupId {
        let effects = s
            .apply(
                Command::NewGroup {
                    tabs: tabs.to_vec(),
                    cwd: "/g".into(),
                },
                ids,
            )
            .unwrap();
        match effects[0] {
            Effect::GroupCreated(g) => g,
            ref other => panic!("{other:?}"),
        }
    }

    #[test]
    fn new_group_moves_tabs_to_the_top_in_order_with_defaults() {
        let (mut s, mut ids, t) = five();
        let g = group_from(&mut s, &mut ids, &[t[3], t[1]]);
        assert_eq!(s.tabs[0].id, t[1]);
        assert_eq!(s.tabs[1].id, t[3]);
        let group = s.group(g).unwrap();
        assert_eq!(group.name, "Group 1");
        assert_eq!(group.color, GroupColor::Blue);
        assert_eq!(s.check(), Ok(()));
        let g2 = group_from(&mut s, &mut ids, &[t[0]]);
        assert_eq!(s.group(g2).unwrap().color, GroupColor::Cyan, "next unused colour");
        assert_eq!(s.group(g2).unwrap().name, "Group 2");
    }

    #[test]
    fn regrouping_the_last_tab_of_a_group_dissolves_the_old_group() {
        let (mut s, mut ids, t) = five();
        let old = group_from(&mut s, &mut ids, &[t[0]]);
        let new = group_from(&mut s, &mut ids, &[t[0], t[1]]);
        assert!(s.group(old).is_none());
        assert_eq!(s.groups.len(), 1);
        assert_eq!(s.groups[0].id, new);
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn new_group_needs_tabs() {
        let (mut s, mut ids, _) = five();
        let r = s.apply(
            Command::NewGroup {
                tabs: vec![],
                cwd: "/".into(),
            },
            &mut ids,
        );
        assert_eq!(r, Err(ModelError::EmptyGroup));
    }

    #[test]
    fn new_group_with_tab_spawns_and_focuses_it() {
        let (mut s, mut ids, _) = five();
        let effects = s
            .apply(Command::NewGroupWithTab { cwd: "/proj".into() }, &mut ids)
            .unwrap();
        let new = s.layout.focused;
        assert!(matches!(effects[0], Effect::SpawnTab { tab, .. } if tab == new));
        assert!(matches!(effects[1], Effect::GroupCreated(_)));
        assert_eq!(s.tabs[0].id, new, "the group sits above the ungrouped tabs");
        assert_eq!(s.groups[0].cwd, PathBuf::from("/proj"));
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn rename_recolor_cwd_and_collapse() {
        let (mut s, mut ids, t) = five();
        let g = group_from(&mut s, &mut ids, &[t[0]]);
        s.apply(
            Command::RenameGroup {
                group: g,
                name: "  api  ".into(),
            },
            &mut ids,
        )
        .unwrap();
        s.apply(
            Command::RecolorGroup {
                group: g,
                color: GroupColor::Pink,
            },
            &mut ids,
        )
        .unwrap();
        s.apply(
            Command::SetGroupCwd {
                group: g,
                cwd: "/srv".into(),
            },
            &mut ids,
        )
        .unwrap();
        s.apply(
            Command::SetGroupCollapsed {
                group: g,
                collapsed: true,
            },
            &mut ids,
        )
        .unwrap();
        let group = s.group(g).unwrap();
        assert_eq!(
            (group.name.as_str(), group.color, group.collapsed),
            ("api", GroupColor::Pink, true)
        );
        assert_eq!(group.cwd, PathBuf::from("/srv"));
        let r = s.apply(
            Command::RenameGroup {
                group: GroupId(999),
                name: "x".into(),
            },
            &mut ids,
        );
        assert_eq!(r, Err(ModelError::UnknownGroup(GroupId(999))));
    }

    #[test]
    fn ungroup_puts_tabs_first_among_ungrouped() {
        let (mut s, mut ids, t) = five();
        let g1 = group_from(&mut s, &mut ids, &[t[0], t[1]]);
        let _g2 = group_from(&mut s, &mut ids, &[t[2]]);
        s.apply(Command::Ungroup(g1), &mut ids).unwrap();
        assert_eq!(order(&s)[0].0, t[2].0, "remaining group stays on top");
        assert_eq!(s.tabs[1].id, t[0]);
        assert_eq!(s.tabs[2].id, t[1]);
        assert_eq!(s.tabs[1].group, None);
        assert!(s.group(g1).is_none());
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn close_group_kills_its_tabs_and_refocuses() {
        let (mut s, mut ids, t) = five();
        let g = group_from(&mut s, &mut ids, &[t[3], t[4]]);
        assert_eq!(s.layout.focused, t[4]);
        let effects = s.apply(Command::CloseGroup(g), &mut ids).unwrap();
        assert!(effects.contains(&Effect::KillTab(t[3])));
        assert!(effects.contains(&Effect::KillTab(t[4])));
        assert_eq!(effects.last(), Some(&Effect::Persist));
        assert_eq!(s.tabs.len(), 3);
        assert!(s.groups.is_empty());
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn closing_a_group_with_every_tab_leaves_a_fresh_tab() {
        let mut ids = IdGen::default();
        let mut s = Session::new(&mut ids, "/h".into());
        let only = s.tabs[0].id;
        let g = group_from(&mut s, &mut ids, &[only]);
        let effects = s.apply(Command::CloseGroup(g), &mut ids).unwrap();
        assert!(
            matches!(&effects[0], Effect::SpawnTab { cwd, .. } if cwd.as_path() == std::path::Path::new("/g"))
        );
        assert!(!effects.contains(&Effect::CloseWindow));
        assert_eq!(s.tabs.len(), 1);
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn move_tab_before_and_after_joins_the_targets_group() {
        let (mut s, mut ids, t) = five();
        let g = group_from(&mut s, &mut ids, &[t[0], t[1]]);
        s.apply(
            Command::MoveTab {
                tab: t[4],
                to: TabDrop::Before(t[1]),
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(
            order(&s)[..3],
            [(t[0].0, Some(g.0)), (t[4].0, Some(g.0)), (t[1].0, Some(g.0))]
        );
        s.apply(
            Command::MoveTab {
                tab: t[0],
                to: TabDrop::After(t[3]),
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(s.tabs.last().unwrap().id, t[0]);
        assert_eq!(s.tabs.last().unwrap().group, None, "moved out of the group");
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn move_tab_into_group_and_to_ungrouped_edges() {
        let (mut s, mut ids, t) = five();
        let g = group_from(&mut s, &mut ids, &[t[0]]);
        s.apply(
            Command::MoveTab {
                tab: t[3],
                to: TabDrop::IntoGroup(g),
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(s.tabs[1].id, t[3]);
        assert_eq!(s.tabs[1].group, Some(g));
        s.apply(
            Command::MoveTab {
                tab: t[3],
                to: TabDrop::UngroupedEnd,
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(s.tabs.last().unwrap().id, t[3]);
        s.apply(
            Command::MoveTab {
                tab: t[3],
                to: TabDrop::UngroupedStart,
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(s.tabs[1].id, t[3], "first after the group");
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn moving_the_last_tab_out_removes_the_group() {
        let (mut s, mut ids, t) = five();
        let g = group_from(&mut s, &mut ids, &[t[2]]);
        s.apply(
            Command::MoveTab {
                tab: t[2],
                to: TabDrop::UngroupedEnd,
            },
            &mut ids,
        )
        .unwrap();
        assert!(s.group(g).is_none());
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn moving_onto_itself_is_a_no_op() {
        let (mut s, mut ids, t) = five();
        let before = s.clone();
        assert!(
            s.apply(
                Command::MoveTab {
                    tab: t[1],
                    to: TabDrop::Before(t[1])
                },
                &mut ids
            )
            .unwrap()
            .is_empty()
        );
        assert_eq!(s, before);
    }

    #[test]
    fn move_group_reorders_groups_and_their_tabs() {
        let (mut s, mut ids, t) = five();
        let a = group_from(&mut s, &mut ids, &[t[0]]);
        let b = group_from(&mut s, &mut ids, &[t[1], t[2]]);
        s.apply(
            Command::MoveGroup {
                group: b,
                before: Some(a),
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(s.groups.iter().map(|g| g.id).collect::<Vec<_>>(), vec![b, a]);
        assert_eq!(
            order(&s)[..3],
            [(t[1].0, Some(b.0)), (t[2].0, Some(b.0)), (t[0].0, Some(a.0))]
        );
        s.apply(
            Command::MoveGroup {
                group: b,
                before: None,
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(s.groups.last().unwrap().id, b);
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn collapsed_group_signals_roll_up_bell_and_error() {
        let (mut s, mut ids, t) = five();
        let g = group_from(&mut s, &mut ids, &[t[0], t[1], t[2]]);
        s.layout = Layout {
            shown: vec![t[4]],
            focused: t[4],
            ratios: SplitRatios::default(),
        };
        assert_eq!(
            s.group_signals(g),
            GroupSignals {
                tabs: 3,
                ..Default::default()
            }
        );
        s.apply(Command::Bell(t[0]), &mut ids).unwrap();
        s.apply(
            Command::SetStatus {
                tab: t[1],
                status: TabStatus::Error { code: 1 },
            },
            &mut ids,
        )
        .unwrap();
        let signals = s.group_signals(g);
        assert!(signals.bell && signals.error && !signals.running && !signals.needs_you);
        s.apply(
            Command::SetStatus {
                tab: t[2],
                status: TabStatus::NeedsYou,
            },
            &mut ids,
        )
        .unwrap();
        assert!(s.group_signals(g).needs_you);
    }

    #[test]
    fn colours_cycle_after_all_eight_are_used() {
        let mut ids = IdGen::default();
        let mut s = Session::new(&mut ids, "/".into());
        for _ in 0..9 {
            s.apply(Command::NewGroupWithTab { cwd: "/".into() }, &mut ids)
                .unwrap();
        }
        let colours: Vec<GroupColor> = s.groups.iter().map(|g| g.color).collect();
        assert_eq!(colours[..8], GroupColor::ALL);
        assert_eq!(s.check(), Ok(()));
    }

    /// Random mixes of tab and group commands never break an invariant.
    #[test]
    fn random_group_commands_keep_invariants() {
        let mut seed: u64 = 0xC0FFEE;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let (mut s, mut ids, _) = five();
        for _ in 0..5_000 {
            let tab = |s: &Session, i: usize| s.tabs[i % s.tabs.len()].id;
            let group = |s: &Session, i: usize| s.groups.get(i % s.groups.len().max(1)).map(|g| g.id);
            let command = match next(11) {
                0 => Command::NewTab {
                    group: group(&s, next(8)).filter(|_| next(2) == 0),
                    cwd: "/".into(),
                    after: None,
                },
                1 => Command::CloseTab(tab(&s, next(64))),
                2 => Command::Activate(tab(&s, next(64))),
                3 => Command::NewGroup {
                    tabs: vec![tab(&s, next(64)), tab(&s, next(64))],
                    cwd: "/".into(),
                },
                4 => Command::NewGroupWithTab { cwd: "/".into() },
                5 => match group(&s, next(8)) {
                    Some(g) => Command::Ungroup(g),
                    None => continue,
                },
                6 => match group(&s, next(8)) {
                    Some(g) => Command::CloseGroup(g),
                    None => continue,
                },
                7 => {
                    let to = match next(5) {
                        0 => TabDrop::Before(tab(&s, next(64))),
                        1 => TabDrop::After(tab(&s, next(64))),
                        2 => match group(&s, next(8)) {
                            Some(g) => TabDrop::IntoGroup(g),
                            None => TabDrop::UngroupedEnd,
                        },
                        3 => TabDrop::UngroupedStart,
                        _ => TabDrop::UngroupedEnd,
                    };
                    Command::MoveTab {
                        tab: tab(&s, next(64)),
                        to,
                    }
                }
                8 => match group(&s, next(8)) {
                    Some(g) => Command::MoveGroup {
                        group: g,
                        before: group(&s, next(8)),
                    },
                    None => continue,
                },
                9 => match group(&s, next(8)) {
                    Some(g) => Command::SetGroupCollapsed {
                        group: g,
                        collapsed: next(2) == 0,
                    },
                    None => continue,
                },
                _ => Command::Bell(tab(&s, next(64))),
            };
            let effects = s.apply(command.clone(), &mut ids).unwrap();
            if effects.contains(&Effect::CloseWindow) {
                continue;
            }
            assert_eq!(s.check(), Ok(()), "after {command:?}");
        }
    }
}
