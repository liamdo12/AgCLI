//! Commands that act across the whole window: renaming tabs, collapsing every group,
//! and moving a group out into a window of its own.

use crate::command::{Effect, ModelError};
use crate::ids::{GroupId, TabId};
use crate::session::{Layout, Session, SplitRatios};

impl Session {
    /// Gives a tab a name of its own; `None` or blank goes back to the program title.
    pub(crate) fn rename_tab(&mut self, tab: TabId, name: Option<String>) -> Result<Vec<Effect>, ModelError> {
        let t = self.tab_mut(tab).ok_or(ModelError::UnknownTab(tab))?;
        let name = name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
        if t.custom_title == name {
            return Ok(Vec::new());
        }
        t.custom_title = name;
        Ok(vec![Effect::Persist])
    }

    pub(crate) fn set_all_groups_collapsed(&mut self, collapsed: bool) -> Vec<Effect> {
        let mut changed = false;
        for group in &mut self.groups {
            changed |= group.collapsed != collapsed;
            group.collapsed = collapsed;
        }
        if changed {
            vec![Effect::Persist]
        } else {
            Vec::new()
        }
    }

    /// True if the group can move to a new window (this window keeps at least one tab).
    pub fn can_extract_group(&self, group: GroupId) -> bool {
        let members = self.group_tabs(group).count();
        members > 0 && members < self.tabs.len()
    }

    /// Removes a group and its tabs from this window and returns them as a new
    /// window's session. The tabs' processes are not stopped: the UI moves the
    /// running terminals to the new window.
    pub(crate) fn extract_group(&mut self, group: GroupId) -> Result<Vec<Effect>, ModelError> {
        let g = self.group(group).ok_or(ModelError::UnknownGroup(group))?.clone();
        if !self.can_extract_group(group) {
            return Err(ModelError::WouldEmptyWindow);
        }
        let tabs: Vec<_> = self.group_tabs(group).cloned().collect();
        let ids: Vec<TabId> = tabs.iter().map(|t| t.id).collect();
        // The new window shows the group's tabs that were on screen here, in slot order.
        let mut shown: Vec<TabId> = self
            .layout
            .shown
            .iter()
            .copied()
            .filter(|t| ids.contains(t))
            .collect();
        if shown.is_empty() {
            shown.push(ids[0]);
        }
        let focused = if shown.contains(&self.layout.focused) {
            self.layout.focused
        } else {
            shown[0]
        };
        for id in &ids {
            // Same layout repair as closing, without stopping the process.
            self.close_tab(*id)?;
        }
        let new = Session {
            groups: vec![g],
            tabs,
            layout: Layout {
                shown,
                focused,
                ratios: SplitRatios::default(),
            },
            max_shown: self.max_shown,
        };
        Ok(vec![Effect::OpenWindow(Box::new(new)), Effect::Persist])
    }
}

#[cfg(test)]
mod tests {
    use crate::command::{Command, Effect, ModelError};
    use crate::ids::{GroupId, IdGen};
    use crate::session::Session;

    fn grouped() -> (Session, IdGen, GroupId) {
        let mut ids = IdGen::default();
        let mut s = Session::new(&mut ids, "/".into());
        for _ in 0..3 {
            s.apply(
                Command::NewTab {
                    group: None,
                    cwd: "/".into(),
                    after: None,
                },
                &mut ids,
            )
            .unwrap();
        }
        let tabs = vec![s.tabs[1].id, s.tabs[2].id];
        let effects = s
            .apply(
                Command::NewGroup {
                    tabs,
                    cwd: "/g".into(),
                },
                &mut ids,
            )
            .unwrap();
        let Effect::GroupCreated(g) = effects[0] else {
            panic!()
        };
        (s, ids, g)
    }

    #[test]
    fn rename_sets_and_clears_a_custom_name() {
        let (mut s, mut ids, _) = grouped();
        let t = s.tabs[0].id;
        s.apply(
            Command::SetTitle {
                tab: t,
                title: "vim".into(),
            },
            &mut ids,
        )
        .unwrap();
        s.apply(
            Command::RenameTab {
                tab: t,
                name: Some("  server  ".into()),
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(s.tab(t).unwrap().display_name(), "server");
        s.apply(
            Command::SetTitle {
                tab: t,
                title: "htop".into(),
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(
            s.tab(t).unwrap().display_name(),
            "server",
            "program titles don't override it"
        );
        s.apply(
            Command::RenameTab {
                tab: t,
                name: Some(" ".into()),
            },
            &mut ids,
        )
        .unwrap();
        assert_eq!(s.tab(t).unwrap().display_name(), "htop");
    }

    #[test]
    fn collapse_and_expand_all_groups() {
        let (mut s, mut ids, g) = grouped();
        assert_eq!(
            s.apply(Command::SetAllGroupsCollapsed(true), &mut ids).unwrap(),
            vec![Effect::Persist]
        );
        assert!(s.group(g).unwrap().collapsed);
        assert!(
            s.apply(Command::SetAllGroupsCollapsed(true), &mut ids)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn extract_group_moves_its_tabs_to_a_new_session_without_killing_them() {
        let (mut s, mut ids, g) = grouped();
        let members: Vec<_> = s.group_tabs(g).map(|t| t.id).collect();
        s.apply(Command::Activate(members[1]), &mut ids).unwrap();
        let effects = s.apply(Command::ExtractGroup(g), &mut ids).unwrap();
        assert!(
            !effects.iter().any(|e| matches!(e, Effect::KillTab(_))),
            "processes keep running"
        );
        let Some(Effect::OpenWindow(new)) = effects.first() else {
            panic!("{effects:?}")
        };
        assert_eq!(new.check(), Ok(()));
        assert_eq!(new.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), members);
        assert_eq!(
            new.layout.focused, members[1],
            "the focused tab stays focused in the new window"
        );
        assert_eq!(s.check(), Ok(()));
        assert!(s.group(g).is_none());
        assert_eq!(s.tabs.len(), 2);
    }

    #[test]
    fn a_group_holding_every_tab_cannot_leave() {
        let mut ids = IdGen::default();
        let mut s = Session::new(&mut ids, "/".into());
        let only = s.tabs[0].id;
        let effects = s
            .apply(
                Command::NewGroup {
                    tabs: vec![only],
                    cwd: "/".into(),
                },
                &mut ids,
            )
            .unwrap();
        let Effect::GroupCreated(g) = effects[0] else {
            panic!()
        };
        assert!(!s.can_extract_group(g));
        assert_eq!(
            s.apply(Command::ExtractGroup(g), &mut ids),
            Err(ModelError::WouldEmptyWindow)
        );
    }
}
