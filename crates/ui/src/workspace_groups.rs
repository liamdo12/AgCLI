//! Group and drag-and-drop operations of the [`Workspace`].

use gpui::{AppContext as _, Context, PathPromptOptions, PromptLevel, Window};
use model::{Command, GroupColor, GroupId, TabDrop, TabId};

use crate::group_menu::GroupMenu;
use crate::sidebar::{DraggedGroup, DraggedTab};
use crate::store::home_dir;
use crate::text_field::{TextField, TextFieldEvent};
use crate::workspace::{DropHint, GroupOffer, SidebarItem, Workspace};

impl Workspace {
    pub(crate) fn toggle_group(&mut self, group: GroupId, window: &mut Window, cx: &mut Context<Self>) {
        let collapsed = self.session.group(group).is_some_and(|g| g.collapsed);
        self.set_group_collapsed(group, !collapsed, window, cx);
    }

    pub(crate) fn set_group_collapsed(
        &mut self,
        group: GroupId,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply(Command::SetGroupCollapsed { group, collapsed }, window, cx);
        // Keep the keyboard cursor on a visible row.
        if collapsed
            && let Some(SidebarItem::Tab(tab)) = self.sidebar_cursor
            && self.session.tab(tab).is_some_and(|t| t.group == Some(group))
        {
            self.sidebar_cursor = Some(SidebarItem::Group(group));
        }
    }

    /// ⌘⇧[: collapse or expand the focused tab's group.
    pub(crate) fn toggle_focused_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(group) = self.session.focused_tab().group {
            self.toggle_group(group, window, cx);
        }
    }

    /// The group listed after `group`, if any.
    pub(crate) fn group_after(&self, group: GroupId) -> Option<GroupId> {
        let groups = &self.session.groups;
        let index = groups.iter().position(|g| g.id == group)?;
        groups.get(index + 1).map(|g| g.id)
    }

    pub(crate) fn set_drop_hint(&mut self, hint: Option<DropHint>, cx: &mut Context<Self>) {
        if self.drop_hint != hint {
            self.drop_hint = hint;
            cx.notify();
        }
    }

    /// A tab was dropped. Rows refine `fallback` with the half the pointer is over.
    pub(crate) fn drop_tab(
        &mut self,
        dragged: &DraggedTab,
        fallback: TabDrop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = match (fallback, self.drop_hint.take()) {
            (TabDrop::Before(row), Some(DropHint::Tab(hint @ (TabDrop::Before(t) | TabDrop::After(t)))))
                if t == row =>
            {
                hint
            }
            _ => fallback,
        };
        self.apply(
            Command::MoveTab {
                tab: dragged.tab,
                to: target,
            },
            window,
            cx,
        );
        // Dropping one ungrouped tab next to another offers to group them.
        let anchor = match target {
            TabDrop::Before(t) | TabDrop::After(t) => Some(t),
            _ => None,
        };
        if let Some(anchor) = anchor
            && dragged.group.is_none()
            && anchor != dragged.tab
            && self.session.tab(anchor).is_some_and(|t| t.group.is_none())
        {
            self.group_offer = Some(GroupOffer {
                target: anchor,
                dropped: dragged.tab,
            });
        }
        cx.notify();
    }

    pub(crate) fn drop_group(
        &mut self,
        dragged: &DraggedGroup,
        onto: Option<GroupId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = match (onto, self.drop_hint.take()) {
            (Some(_), Some(DropHint::Group { before })) => before,
            (onto, _) => onto,
        };
        self.apply(
            Command::MoveGroup {
                group: dragged.group,
                before,
            },
            window,
            cx,
        );
    }

    pub(crate) fn create_group_from(
        &mut self,
        tabs: Vec<TabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cwd) = tabs
            .first()
            .and_then(|t| self.session.tab(*t))
            .map(|t| t.cwd.clone())
        else {
            return;
        };
        let mut ordered: Vec<TabId> = self
            .session
            .tabs
            .iter()
            .map(|t| t.id)
            .filter(|t| tabs.contains(t))
            .collect();
        ordered.dedup();
        self.apply(Command::NewGroup { tabs: ordered, cwd }, window, cx);
    }

    /// Footer "New group" / Shell ▸ New Group: a group with a new tab, menu open to name it.
    /// "New group": with presets saved, the palette offers them (and an empty group);
    /// otherwise an empty group is created at once.
    pub(crate) fn new_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_presets = cx
            .try_global::<crate::settings::Settings>()
            .is_some_and(|s| !s.tabs.group_presets.is_empty());
        if has_presets && self.palette.as_ref().map(|p| p.mode) != Some(crate::palette::PaletteMode::NewGroup)
        {
            return self.open_palette(crate::palette::PaletteMode::NewGroup, window, cx);
        }
        self.new_group_from_preset(None, window, cx);
    }

    /// Creates a group with one tab, from preset `index` (or an empty group for `None`).
    pub(crate) fn new_group_from_preset(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preset = index.and_then(|i| {
            cx.try_global::<crate::settings::Settings>()
                .and_then(|s| s.tabs.group_presets.get(i).cloned())
        });
        let cwd = preset
            .as_ref()
            .and_then(|p| p.folder.clone())
            .filter(|f| f.is_dir())
            .or_else(|| self.focused_cwd(cx))
            .unwrap_or_else(home_dir);
        self.pending_preset = preset;
        self.apply(Command::NewGroupWithTab { cwd }, window, cx);
    }

    pub(crate) fn open_group_menu(&mut self, group: GroupId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.session.group(group).map(|g| g.name.clone()) else {
            return;
        };
        let field = cx.new(|cx| TextField::new(name, "Group name", cx));
        let events = cx.subscribe_in(
            &field,
            window,
            move |ws, _, event: &TextFieldEvent, window, cx| match event {
                TextFieldEvent::Confirmed(name) => {
                    ws.apply(
                        Command::RenameGroup {
                            group,
                            name: name.clone(),
                        },
                        window,
                        cx,
                    );
                    ws.close_group_menu(window, cx);
                    ws.focus_terminal(window, cx);
                }
                TextFieldEvent::Cancelled => {
                    ws.close_group_menu(window, cx);
                    ws.focus_terminal(window, cx);
                }
                TextFieldEvent::Changed(_) => {}
            },
        );
        field.update(cx, |f, cx| f.focus_and_select_all(window, cx));
        self.group_menu = Some(GroupMenu {
            group,
            name: field,
            _events: events,
        });
        cx.notify();
    }

    pub(crate) fn close_group_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.group_menu.take() {
            if menu.name.read(cx).focus_handle_ref().is_focused(window) {
                self.focus_terminal(window, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn recolor_group(
        &mut self,
        group: GroupId,
        color: GroupColor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply(Command::RecolorGroup { group, color }, window, cx);
    }

    /// Opens the native folder picker for the group's "New tabs open in" folder.
    pub(crate) fn choose_group_folder(
        &mut self,
        group: GroupId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(cwd) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |ws, window, cx| {
                    ws.apply(Command::SetGroupCwd { group, cwd }, window, cx)
                });
            }
        })
        .detach();
    }

    pub(crate) fn new_tab_in_group(&mut self, group: GroupId, window: &mut Window, cx: &mut Context<Self>) {
        self.close_group_menu(window, cx);
        let Some(cwd) = self.session.group(group).map(|g| g.cwd.clone()) else {
            return;
        };
        self.apply(
            Command::NewTab {
                group: Some(group),
                cwd,
                after: None,
            },
            window,
            cx,
        );
        self.focus_terminal(window, cx);
    }

    pub(crate) fn ungroup(&mut self, group: GroupId, window: &mut Window, cx: &mut Context<Self>) {
        self.close_group_menu(window, cx);
        self.apply(Command::Ungroup(group), window, cx);
    }

    /// Closes the group's tabs, asking first if any of them is running a program.
    pub(crate) fn close_group(&mut self, group: GroupId, window: &mut Window, cx: &mut Context<Self>) {
        self.close_group_menu(window, cx);
        let Some(name) = self.session.group(group).map(|g| g.name.clone()) else {
            return;
        };
        let running = self
            .session
            .group_tabs(group)
            .filter(|t| {
                self.terminal(t.id)
                    .is_some_and(|s| s.read(cx).core().has_foreground_job())
            })
            .count();
        if running == 0 {
            self.apply(Command::CloseGroup(group), window, cx);
            self.focus_terminal(window, cx);
            return;
        }
        let detail = if running == 1 {
            "1 tab is running a program. Closing the group stops it.".to_owned()
        } else {
            format!("{running} tabs are running programs. Closing the group stops them.")
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Close group “{name}”?"),
            Some(&detail),
            &["Close Group", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |ws, window, cx| {
                    ws.apply(Command::CloseGroup(group), window, cx);
                    ws.focus_terminal(window, cx);
                });
            }
        })
        .detach();
    }
}
