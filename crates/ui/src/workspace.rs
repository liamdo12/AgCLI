//! A window's root view. It owns the window's [`Session`] (pure model), one running
//! terminal per tab, and views only for the tabs on screen. All layout and tab rules
//! live in the model; this type runs the model's effects.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui::{
    AppContext as _, BorrowAppContext, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement,
    Render, Styled, Subscription, Window, div, prelude::*, px, rgb,
};
use model::{Command, Effect, GroupId, Session, TabDrop, TabId, TabStatus};

use crate::group_menu::GroupMenu;
use crate::settings::Settings;
use crate::store::{SessionStore, WindowKey, home_dir};
use crate::terminal_session::{SessionEvent, TerminalSession};
use crate::terminal_view::{TerminalView, TerminalViewEvent};
use crate::title_bar::title_bar;
use crate::{CloseTab, FocusSidebar, NewGroup, NewTab, ToggleGroupCollapse, sidebar, status_bar};

/// A tab's running shell, or why it could not start.
enum TabTerminal {
    Running {
        session: Entity<TerminalSession>,
        _events: Subscription,
    },
    Failed(String),
}

/// A row in the sidebar that keyboard navigation can visit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SidebarItem {
    Group(GroupId),
    Tab(TabId),
}

/// Where the item being dragged would land, shown as a line in the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropHint {
    Tab(TabDrop),
    Group { before: Option<GroupId> },
}

/// "Create group" offered after dropping an ungrouped tab next to another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GroupOffer {
    pub target: TabId,
    pub dropped: TabId,
}

pub struct Workspace {
    pub(crate) key: WindowKey,
    pub(crate) session: Session,
    terminals: HashMap<TabId, TabTerminal>,
    views: HashMap<TabId, (Entity<TerminalView>, Subscription)>,
    pub(crate) sidebar_focus: FocusHandle,
    /// Row highlighted by keyboard navigation in the sidebar.
    pub(crate) sidebar_cursor: Option<SidebarItem>,
    pub(crate) drop_hint: Option<DropHint>,
    pub(crate) group_offer: Option<GroupOffer>,
    pub(crate) group_menu: Option<GroupMenu>,
}

impl Workspace {
    /// Opens a window's workspace, starting every tab's shell in its saved folder.
    pub fn new(key: WindowKey, session: Session, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.on_release(move |_, cx| SessionStore::remove_window(cx, key))
            .detach();
        let mut workspace = Self {
            key,
            session,
            terminals: HashMap::new(),
            views: HashMap::new(),
            sidebar_focus: cx.focus_handle(),
            sidebar_cursor: None,
            drop_hint: None,
            group_offer: None,
            group_menu: None,
        };
        let tabs: Vec<(TabId, PathBuf)> = workspace
            .session
            .tabs
            .iter()
            .map(|t| (t.id, t.cwd.clone()))
            .collect();
        for (tab, cwd) in tabs {
            workspace.spawn_terminal(tab, cwd, cx);
        }
        workspace.sync_views(window, cx);
        workspace.focus_terminal(window, cx);
        workspace
    }

    /// Applies a model command and carries out its effects.
    pub(crate) fn apply(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        self.group_offer = None;
        let result =
            cx.update_global::<SessionStore, _>(|store, _| self.session.apply(command, &mut store.ids));
        let effects = match result {
            Ok(effects) => effects,
            Err(error) => {
                tracing::warn!(%error, "command rejected");
                return;
            }
        };
        for effect in effects {
            match effect {
                Effect::SpawnTab { tab, cwd } => self.spawn_terminal(tab, cwd, cx),
                Effect::KillTab(tab) => {
                    // Dropping the session entity stops the shell (SIGHUP).
                    self.terminals.remove(&tab);
                    self.views.remove(&tab);
                }
                Effect::CloseWindow => {
                    window.remove_window();
                    return;
                }
                Effect::Persist => SessionStore::update(cx, self.key, &self.session),
                Effect::GroupCreated(group) => self.open_group_menu(group, window, cx),
            }
        }
        self.sync_views(window, cx);
        cx.notify();
    }

    fn spawn_terminal(&mut self, tab: TabId, cwd: PathBuf, cx: &mut Context<Self>) {
        let settings = cx.try_global::<Settings>().cloned().unwrap_or_default();
        let cwd = if cwd.is_dir() { cwd } else { home_dir() };
        let terminal = match TerminalSession::start(Some(cwd), &settings) {
            Ok(started) => {
                let session = cx.new(|cx| TerminalSession::new(started, cx));
                let subscription = cx.subscribe(&session, move |this, session, event, cx| {
                    this.on_session_event(tab, &session, event, cx);
                });
                TabTerminal::Running {
                    session,
                    _events: subscription,
                }
            }
            Err(error) => {
                tracing::error!(%error, "failed to start shell");
                TabTerminal::Failed(format!("Could not start the shell: {error}"))
            }
        };
        self.terminals.insert(tab, terminal);
    }

    fn on_session_event(
        &mut self,
        tab: TabId,
        session: &Entity<TerminalSession>,
        event: &SessionEvent,
        cx: &mut Context<Self>,
    ) {
        let command = match event {
            SessionEvent::Bell => Command::Bell(tab),
            SessionEvent::Exited(code) => Command::SetStatus {
                tab,
                status: match code {
                    Some(0) => TabStatus::Done,
                    Some(code) => TabStatus::Error { code: *code },
                    None => TabStatus::Error { code: -1 },
                },
            },
            SessionEvent::TitleChanged => {
                let s = session.read(cx);
                let cwd = s.cwd().cloned();
                let title = tab_title(s.title(), cwd.as_deref());
                self.apply_without_window(Command::SetTitle { tab, title }, cx);
                match cwd {
                    Some(cwd) => Command::SetCwd { tab, cwd },
                    None => return,
                }
            }
        };
        self.apply_without_window(command, cx);
    }

    /// For commands that never change the layout (status, title, cwd), which arrive
    /// from terminal events where no window handle is at hand.
    fn apply_without_window(&mut self, command: Command, cx: &mut Context<Self>) {
        let result =
            cx.update_global::<SessionStore, _>(|store, _| self.session.apply(command, &mut store.ids));
        match result {
            Ok(effects) => {
                if effects.contains(&Effect::Persist) {
                    SessionStore::update(cx, self.key, &self.session);
                }
                cx.notify();
            }
            Err(error) => tracing::warn!(%error, "command rejected"),
        }
    }

    /// Creates views for tabs on screen and drops views of hidden tabs (their
    /// terminals keep running).
    fn sync_views(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.session.layout.shown.clone();
        self.views.retain(|tab, _| shown.contains(tab));
        for tab in shown {
            if self.views.contains_key(&tab) {
                continue;
            }
            let Some(TabTerminal::Running { session, .. }) = self.terminals.get(&tab) else {
                continue;
            };
            let session = session.clone();
            let view = cx.new(|cx| TerminalView::new(session, window, cx));
            let subscription =
                cx.subscribe_in(&view, window, move |this, _, event, window, cx| match event {
                    TerminalViewEvent::TitleChanged => cx.notify(),
                    TerminalViewEvent::RestartRequested => this.restart(tab, window, cx),
                    TerminalViewEvent::Focused => {
                        if this.session.layout.focused != tab {
                            this.apply(Command::Activate(tab), window, cx);
                        }
                    }
                });
            self.views.insert(tab, (view, subscription));
        }
    }

    /// Starts a new shell for a tab whose shell exited, in the tab's last folder.
    fn restart(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cwd) = self.session.tab(tab).map(|t| t.cwd.clone()) else {
            return;
        };
        self.views.remove(&tab);
        self.spawn_terminal(tab, cwd, cx);
        self.apply(
            Command::SetStatus {
                tab,
                status: TabStatus::Idle,
            },
            window,
            cx,
        );
        self.focus_terminal(window, cx);
    }

    pub(crate) fn focus_terminal(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((view, _)) = self.views.get(&self.session.layout.focused) {
            view.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    /// Clicking a tab in the sidebar (or Enter on it).
    pub(crate) fn activate_tab(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.apply(Command::Activate(tab), window, cx);
        self.sidebar_cursor = None;
        self.focus_terminal(window, cx);
    }

    fn new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.session.focused_tab();
        let group = focused.group;
        // New tabs open in the group's folder, or next to the focused tab.
        let cwd = group
            .and_then(|g| self.session.group(g))
            .map(|g| g.cwd.clone())
            .or_else(|| self.focused_cwd(cx))
            .unwrap_or_else(home_dir);
        self.apply(Command::NewTab { group, cwd }, window, cx);
        self.focus_terminal(window, cx);
    }

    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.session.layout.focused;
        self.apply(Command::CloseTab(tab), window, cx);
        self.focus_terminal(window, cx);
    }

    fn focus_sidebar(&mut self, _: &FocusSidebar, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_cursor = Some(SidebarItem::Tab(self.session.layout.focused));
        self.sidebar_focus.focus(window, cx);
        cx.notify();
    }

    /// The focused tab's live folder (from the shell) or its saved one.
    pub(crate) fn focused_cwd(&self, cx: &Context<Self>) -> Option<PathBuf> {
        let tab = self.session.focused_tab();
        self.terminal(tab.id)
            .and_then(|s| s.read(cx).cwd().cloned())
            .or_else(|| Some(tab.cwd.clone()))
    }

    pub(crate) fn terminal(&self, tab: TabId) -> Option<&Entity<TerminalSession>> {
        match self.terminals.get(&tab)? {
            TabTerminal::Running { session, .. } => Some(session),
            TabTerminal::Failed(_) => None,
        }
    }

    fn render_tab_area(&self) -> impl IntoElement {
        let focused = self.session.layout.focused;
        let body = match (self.views.get(&focused), self.terminals.get(&focused)) {
            (Some((view, _)), _) => div().size_full().child(view.clone()),
            (None, Some(TabTerminal::Failed(message))) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(theme::status::ERROR_TEXT))
                .child(message.clone()),
            _ => div().size_full(),
        };
        div().flex_1().min_h_0().min_w_0().child(body)
    }
}

/// The name shown for a tab: the program's title if it set one, else its folder.
pub fn tab_title(program_title: Option<&str>, cwd: Option<&Path>) -> String {
    match program_title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(title) => title.to_owned(),
        None => cwd.map(display_path).unwrap_or_else(|| "Shell".to_owned()),
    }
}

/// Shows a path with the home folder as `~`.
pub fn display_path(path: &Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(home) if path.starts_with(&home) => {
            let rest = path.strip_prefix(&home).unwrap_or(path);
            if rest.as_os_str().is_empty() {
                "~".to_owned()
            } else {
                format!("~/{}", rest.display())
            }
        }
        _ => path.display().to_string(),
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.session.focused_tab();
        let group = focused
            .group
            .and_then(|g| self.session.group(g))
            .map(|g| g.name.clone());
        let title = match &group {
            Some(group) => format!("{} — {group}", display_title(focused)),
            None => display_title(focused),
        };
        let running = self
            .terminal(focused.id)
            .is_some_and(|s| s.read(cx).exit_code().is_none() && s.read(cx).core().has_foreground_job());
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::bg::APP))
            .font_family(theme::font::UI)
            .text_size(px(theme::size::UI_FONT))
            .text_color(rgb(theme::text::PRIMARY))
            .on_action(cx.listener(Self::new_tab))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::focus_sidebar))
            .on_action(cx.listener(|ws, _: &NewGroup, window, cx| ws.new_group(window, cx)))
            .on_action(
                cx.listener(|ws, _: &ToggleGroupCollapse, window, cx| ws.toggle_focused_group(window, cx)),
            )
            .child(title_bar(title.into(), running))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(sidebar::render(self, window, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(self.render_tab_area())
                            .child(status_bar::render(self, cx)),
                    ),
            )
    }
}

/// Title shown in the sidebar row and title bar.
pub(crate) fn display_title(tab: &model::Tab) -> String {
    if tab.title.trim().is_empty() {
        display_path(&tab.cwd)
    } else {
        tab.title.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_shown_as_tilde() {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        assert_eq!(display_path(&home), "~");
        assert_eq!(display_path(&home.join("src/app")), "~/src/app");
        assert_eq!(display_path(Path::new("/tmp")), "/tmp");
    }

    #[test]
    fn program_title_wins_over_folder() {
        assert_eq!(
            tab_title(Some("vim main.rs"), Some(Path::new("/tmp"))),
            "vim main.rs"
        );
        assert_eq!(tab_title(Some("  "), Some(Path::new("/tmp"))), "/tmp");
        assert_eq!(tab_title(None, None), "Shell");
    }
}
