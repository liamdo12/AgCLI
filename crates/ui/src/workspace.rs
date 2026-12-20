//! A window's root view. It owns the window's [`Session`] (pure model), one running
//! terminal per tab, and views only for the tabs on screen. All layout and tab rules
//! live in the model; this type runs the model's effects.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui::{
    AnimationExt as _, AppContext as _, BorrowAppContext, Context, Entity, FocusHandle, Focusable,
    IntoElement, ParentElement, Render, Styled, Subscription, Window, div, prelude::*, px, rgb,
};
use model::{Command, Direction, Effect, GroupId, Session, TabDrop, TabId, TabStatus};

use crate::group_menu::GroupMenu;
use crate::palette::PaletteMode;
use crate::settings::Settings;
use crate::store::{SessionStore, WindowKey, home_dir};
use crate::terminal_session::{ProgramAttention, SessionEvent, TerminalSession};
use crate::terminal_view::{TerminalView, TerminalViewEvent};
use crate::title_bar::{TitleBarState, title_bar};
use crate::{
    CloseTab, CollapseAllGroups, DecreaseFontSize, FocusPanelDown, FocusPanelLeft, FocusPanelRight,
    FocusPanelUp, FocusSidebar, HideFocusedPanel, IncreaseFontSize, JumpToTab1, JumpToTab2, JumpToTab3,
    JumpToTab4, JumpToTab5, JumpToTab6, JumpToTab7, JumpToTab8, JumpToTab9, MoveGroupToNewWindow,
    MoveTabToGroup, NewGroup, NewTab, OpenPalette, RenameTab, ResetFontSize, ShowBeside, ShowTabBeside,
    ToggleGroupCollapse, ToggleSidebar, sidebar, status_bar, tab_area,
};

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
    pub(crate) palette: Option<crate::palette::Palette>,
    /// The sidebar is collapsed to the 60px rail.
    pub(crate) rail: bool,
    /// Bumped on every sidebar toggle so the width animation restarts.
    rail_toggles: usize,
    /// Re-render when settings (or a settings problem) change.
    _settings_observers: Vec<Subscription>,
    /// Parse counters at the last overlay refresh, for MB/s per tab.
    diag_prev: HashMap<TabId, (u64, std::time::Instant)>,
    /// Redraws the diagnostics overlay twice a second while it is showing.
    diag_refresh: Option<gpui::Task<()>>,
    /// The right-click menu of a tab, and where it was opened.
    pub(crate) tab_menu: Option<(TabId, gpui::Point<gpui::Pixels>)>,
    /// A tab whose name is being edited in place in the sidebar.
    pub(crate) renaming: Option<crate::tab_menu::InlineRename>,
    /// The Settings screen, shown instead of the tab area while open.
    pub(crate) settings_screen: Option<(Entity<crate::settings_ui::SettingsScreen>, Subscription)>,
    /// The preset to apply to the group being created.
    pub(crate) pending_preset: Option<model::settings::GroupPreset>,
    /// When each tab's current command started (long-command notifications).
    running_since: HashMap<TabId, std::time::Instant>,
    /// Tab hover card: timing state, the tab under the pointer, the delay timer, and
    /// the last preview lines (kept when the grid is busy).
    pub(crate) hover: crate::hover_card::HoverState,
    hovered_tab: Option<TabId>,
    hover_timer: Option<gpui::Task<()>>,
    pub(crate) hover_lines: (TabId, Vec<term::preview::PreviewLine>),
    /// Horizontal tab strip: its scroll position and the focused tab's item index (so the
    /// focused tab is scrolled into view only when it changes).
    pub(crate) strip_scroll: gpui::ScrollHandle,
    pub(crate) strip_focused_index: std::cell::Cell<Option<usize>>,
}

impl Workspace {
    /// Opens a window's workspace, starting every tab's shell in its saved folder.
    pub fn new(key: WindowKey, session: Session, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_terminals(key, session, HashMap::new(), window, cx)
    }

    /// Like [`Workspace::new`], but tabs found in `existing` keep that running terminal
    /// (used when a group moves to a new window).
    pub fn with_terminals(
        key: WindowKey,
        session: Session,
        mut existing: HashMap<TabId, Entity<TerminalSession>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(move |_, cx| SessionStore::remove_window(cx, key))
            .detach();
        crate::windows::register_workspace(cx.entity().downgrade(), cx);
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
            palette: None,
            rail: cx
                .try_global::<Settings>()
                .is_some_and(|s| s.tabs.start_collapsed),
            rail_toggles: 0,
            tab_menu: None,
            renaming: None,
            settings_screen: None,
            pending_preset: None,
            running_since: HashMap::new(),
            hover: Default::default(),
            hovered_tab: None,
            hover_timer: None,
            hover_lines: (TabId(0), Vec::new()),
            strip_scroll: gpui::ScrollHandle::new(),
            strip_focused_index: std::cell::Cell::new(None),
            _settings_observers: vec![
                cx.observe_global::<Settings>(|ws, cx| {
                    ws.sync_max_shown(cx);
                    cx.notify()
                }),
                cx.observe_global::<crate::settings::SettingsProblem>(|_, cx| cx.notify()),
                cx.observe_global::<crate::diagnostics::DiagnosticsOverlay>(|ws, cx| {
                    ws.update_diagnostics_refresh(cx)
                }),
                // "Match macOS": follow the system switching between light and dark.
                cx.observe_window_appearance(window, |_, _, cx| crate::appearance::apply(cx)),
                cx.observe_global::<crate::updates::UpdateAvailable>(|_, cx| cx.notify()),
            ],
            diag_prev: HashMap::new(),
            diag_refresh: None,
        };
        workspace.update_diagnostics_refresh(cx);
        workspace.session.max_shown = cx
            .try_global::<Settings>()
            .map_or(model::MAX_SHOWN, |s| usize::from(s.tabs.max_on_screen));
        let tabs: Vec<(TabId, PathBuf)> = workspace
            .session
            .tabs
            .iter()
            .map(|t| (t.id, t.cwd.clone()))
            .collect();
        for (tab, cwd) in tabs {
            match existing.remove(&tab) {
                Some(terminal) => workspace.adopt_terminal(tab, terminal, cx),
                None => workspace.spawn_terminal(tab, cwd, cx),
            }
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
                Effect::GroupCreated(group) => match self.pending_preset.take() {
                    // A group made from a preset gets its name, colour and folder.
                    Some(preset) => {
                        self.apply(
                            Command::RenameGroup {
                                group,
                                name: preset.name,
                            },
                            window,
                            cx,
                        );
                        self.apply(
                            Command::RecolorGroup {
                                group,
                                color: preset.color,
                            },
                            window,
                            cx,
                        );
                        if let Some(cwd) = preset.folder {
                            self.apply(Command::SetGroupCwd { group, cwd }, window, cx);
                        }
                    }
                    None => self.open_group_menu(group, window, cx),
                },
                Effect::OpenWindow(new) => {
                    // Running terminals move with their tabs; nothing is restarted.
                    let mut moving = HashMap::new();
                    for tab in new.tabs.iter().map(|t| t.id) {
                        self.views.remove(&tab);
                        if let Some(TabTerminal::Running { session, .. }) = self.terminals.remove(&tab) {
                            moving.insert(tab, session);
                        }
                    }
                    crate::windows::open_workspace_window(*new, moving, cx);
                }
            }
        }
        self.sync_views(window, cx);
        cx.notify();
    }

    fn adopt_terminal(&mut self, tab: TabId, session: Entity<TerminalSession>, cx: &mut Context<Self>) {
        let subscription = cx.subscribe(&session, move |this, session, event, cx| {
            this.on_session_event(tab, &session, event, cx);
        });
        self.terminals.insert(
            tab,
            TabTerminal::Running {
                session,
                _events: subscription,
            },
        );
    }

    fn spawn_terminal(&mut self, tab: TabId, cwd: PathBuf, cx: &mut Context<Self>) {
        let settings = cx.try_global::<Settings>().cloned().unwrap_or_default();
        let cwd = if cwd.is_dir() { cwd } else { home_dir() };
        let integration = cx
            .try_global::<crate::terminal_session::IntegrationDir>()
            .and_then(|d| d.0.clone());
        let terminal = match TerminalSession::start(Some(cwd), &settings, integration.as_deref()) {
            Ok(started) => {
                let session = cx.new(|cx| TerminalSession::new(started, cx));
                return self.adopt_terminal(tab, session, cx);
            }
            Err(error) => {
                tracing::error!(%error, "failed to start shell");
                TabTerminal::Failed(format!("Could not start the shell: {error}"))
            }
        };
        self.terminals.insert(tab, terminal);
    }

    pub(crate) fn running_since(&self, tab: TabId) -> Option<std::time::Instant> {
        self.running_since.get(&tab).copied()
    }

    /// The pointer entered or left a tab in the sidebar, rail or strip.
    pub(crate) fn hover_tab(
        &mut self,
        tab: TabId,
        hovered: bool,
        anchor: crate::hover_card::Anchor,
        cx: &mut Context<Self>,
    ) {
        use crate::hover_card::HoverAction;
        let now = std::time::Instant::now();
        let action = if hovered {
            self.hovered_tab = Some(tab);
            let delay = std::time::Duration::from_millis(cx.global::<Settings>().tabs.preview_delay.millis());
            self.hover.enter(tab, anchor, delay, now)
        } else {
            if self.hovered_tab == Some(tab) {
                self.hovered_tab = None;
            }
            self.hover.leave(tab, now)
        };
        match action {
            HoverAction::None => {}
            HoverAction::Redraw => cx.notify(),
            HoverAction::Wait(generation, delay) => {
                self.hover_timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = this.update(cx, |ws, cx| {
                        if ws.hover.elapsed(generation) == HoverAction::Redraw {
                            cx.notify();
                        }
                    });
                }));
            }
        }
    }

    /// A click, scroll or key press hides the hover card.
    pub(crate) fn dismiss_hover(&mut self, cx: &mut Context<Self>) {
        if self.hover.dismiss(self.hovered_tab) == crate::hover_card::HoverAction::Redraw {
            cx.notify();
        }
    }

    /// Posts a notification for an event in a tab that isn't on screen. `body` replaces
    /// the default detail (group and folder).
    fn notify_hidden(
        &mut self,
        tab: TabId,
        event: crate::notify::Event,
        body: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.session.is_shown(tab) {
            return;
        }
        let Some(t) = self.session.tab(tab) else { return };
        let title = display_title(t);
        let detail = body.filter(|b| !b.is_empty()).unwrap_or_else(|| {
            t.group
                .and_then(|g| self.session.group(g))
                .map(|g| format!("{} · {}", g.name, display_path(&t.cwd)))
                .unwrap_or_else(|| display_path(&t.cwd))
        });
        crate::notify::notify(self.key, tab, event, &title, &detail, cx);
    }

    /// Notifies when a command that ran long enough finishes in a tab that isn't on screen.
    fn track_long_command(&mut self, tab: TabId, status: term::status::Status, cx: &mut Context<Self>) {
        use term::status::Status;
        match status {
            Status::Running => {
                self.running_since.insert(tab, std::time::Instant::now());
            }
            // A program waiting on the user hasn't finished.
            Status::NeedsYou => {}
            Status::Done | Status::Error { .. } | Status::Failed | Status::Idle => {
                let Some(started) = self.running_since.remove(&tab) else {
                    return;
                };
                let seconds = started.elapsed().as_secs();
                let min = u64::from(cx.global::<Settings>().notifications.long_command_seconds);
                if seconds < min || self.session.is_shown(tab) || status == Status::Idle {
                    return;
                }
                let Some(t) = self.session.tab(tab) else { return };
                let title = display_title(t);
                let exit_code = match status {
                    Status::Error { code } => Some(code),
                    _ => Some(0),
                };
                let event = crate::notify::Event::LongCommandDone { seconds, exit_code };
                crate::notify::notify(self.key, tab, event, &title, &display_path(&t.cwd), cx);
            }
        }
    }

    fn on_session_event(
        &mut self,
        tab: TabId,
        session: &Entity<TerminalSession>,
        event: &SessionEvent,
        cx: &mut Context<Self>,
    ) {
        let command = match event {
            SessionEvent::Bell => {
                self.notify_hidden(tab, crate::notify::Event::Bell, None, cx);
                Command::Bell(tab)
            }
            SessionEvent::ProgramAttention(attention) => {
                let (event, body) = match attention {
                    ProgramAttention::NeedsYou { app, msg } => (
                        crate::notify::Event::ProgramNeedsYou { app: app.clone() },
                        msg.clone(),
                    ),
                    ProgramAttention::Finished { app } => {
                        (crate::notify::Event::ProgramDone { app: app.clone() }, None)
                    }
                };
                self.notify_hidden(tab, event, body, cx);
                return;
            }
            SessionEvent::ClaudeChanged(claude) => Command::SetClaude { tab, claude: *claude },
            SessionEvent::Notification { title, body } => {
                let event = crate::notify::Event::Program { title: title.clone() };
                self.notify_hidden(tab, event, Some(body.clone()), cx);
                return;
            }
            SessionEvent::StatusChanged(status) => {
                if session.read(cx).program_reporting() {
                    // The program reports its own progress; it isn't a long shell command.
                    self.running_since.remove(&tab);
                } else {
                    self.track_long_command(tab, *status, cx);
                }
                Command::SetStatus {
                    tab,
                    status: tab_status(*status),
                }
            }
            // The exit code arrives as a status change; the view shows the restart hint.
            SessionEvent::Exited(_) => return,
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
                    TerminalViewEvent::OpenFileAtLine { path, line, column } => {
                        this.open_file_at_line(tab, path.clone(), *line, *column, window, cx)
                    }
                });
            self.views.insert(tab, (view, subscription));
        }
    }

    /// Opens `path` at `line` in the user's editor. Finding the editor may ask a login
    /// shell, so it runs off the UI thread. Terminal editors open in a new tab, shown
    /// beside the tab the link was in when there is room.
    fn open_file_at_line(
        &mut self,
        from: TabId,
        path: std::path::PathBuf,
        line: u32,
        column: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::editor::{self, EditorLaunch};
        let resolve = cx.background_executor().spawn(async { editor::user_editor() });
        cx.spawn_in(window, async move |this, cx| {
            let editor_value = resolve.await;
            let launch = editor::launch_for(editor_value.as_deref(), &path, Some(line), column);
            this.update_in(cx, |this, window, cx| match launch {
                EditorLaunch::System => cx.open_with_system(&path),
                EditorLaunch::Spawn { program, args } => {
                    if let Err(error) = editor::spawn(&program, &args) {
                        tracing::warn!(%error, program, "could not start the editor");
                        cx.open_with_system(&path);
                    }
                }
                EditorLaunch::InTab(command) => {
                    let group = this.session.tab(from).and_then(|t| t.group);
                    let cwd = editor::folder_of(&path);
                    this.apply(
                        Command::NewTab {
                            group,
                            cwd,
                            after: Some(from),
                        },
                        window,
                        cx,
                    );
                    let new_tab = this.session.layout.focused;
                    if let Some(terminal) = this.terminal(new_tab).cloned() {
                        // The shell reads it once it has started (the PTY keeps typed input).
                        terminal.read(cx).write(format!("{command}\r").into_bytes());
                    }
                    if this.session.layout.shown.len() < this.session.max_shown {
                        this.apply(Command::ShowBeside(Some(from)), window, cx);
                        this.apply(Command::Activate(new_tab), window, cx);
                    }
                    this.focus_terminal(window, cx);
                }
            })
            .ok();
        })
        .detach();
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
    /// ⌘, / ⚙ / the app menu: shows the Settings screen with its search focused.
    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let screen = match &self.settings_screen {
            Some((screen, _)) => screen.clone(),
            None => {
                let screen = cx.new(crate::settings_ui::SettingsScreen::new);
                let me = cx.entity().downgrade();
                screen.update(cx, |s, _| s.workspace = Some(me));
                let sub = cx.subscribe_in(&screen, window, |ws, _, event, window, cx| match event {
                    crate::settings_ui::SettingsEvent::Close => ws.close_settings(window, cx),
                });
                self.settings_screen = Some((screen.clone(), sub));
                screen
            }
        };
        screen.update(cx, |s, cx| s.focus_search(window, cx));
        cx.notify();
    }

    /// A `.vttconfig` file was dropped on the window or opened from Finder: show what
    /// importing it would change.
    pub fn preview_import(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(window, cx);
        if let Some((screen, _)) = &self.settings_screen {
            screen.update(cx, |s, cx| s.open_import(path, cx));
        }
    }

    pub(crate) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_screen.take().is_some() {
            self.focus_terminal(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn activate_tab(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_screen = None;
        self.apply(Command::Activate(tab), window, cx);
        self.sidebar_cursor = None;
        self.focus_terminal(window, cx);
    }

    fn new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.session.focused_tab();
        let group = focused.group;
        let group_folder = group.and_then(|g| self.session.group(g)).map(|g| g.cwd.clone());
        let cwd = match cx.global::<Settings>().general.new_tab_folder {
            model::settings::NewTabFolder::Home => home_dir(),
            model::settings::NewTabFolder::GroupFolder => group_folder
                .or_else(|| self.focused_cwd(cx))
                .unwrap_or_else(home_dir),
            model::settings::NewTabFolder::CurrentFolder => self.focused_cwd(cx).unwrap_or_else(home_dir),
        };
        let after = match cx.global::<Settings>().tabs.new_tab_placement {
            model::settings::NewTabPlacement::AfterFocused => Some(focused.id),
            model::settings::NewTabPlacement::EndOfGroup => None,
        };
        self.apply(Command::NewTab { group, cwd, after }, window, cx);
        self.focus_terminal(window, cx);
    }

    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.session.layout.focused;
        self.request_close_tab(tab, window, cx);
    }

    fn focus_sidebar(&mut self, _: &FocusSidebar, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_cursor = Some(SidebarItem::Tab(self.session.layout.focused));
        self.sidebar_focus.focus(window, cx);
        cx.notify();
    }

    /// The 280px sidebar or the 60px rail, with a 150ms width animation on toggle
    /// (skipped when macOS "Reduce motion" is on).
    fn render_side_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let (from, to) = if self.rail {
            (sidebar_width(cx), theme::size::RAIL)
        } else {
            (theme::size::RAIL, sidebar_width(cx))
        };
        let content = if self.rail {
            crate::rail::render(self, cx).into_any_element()
        } else {
            sidebar::render(self, window, cx).into_any_element()
        };
        let panel = div().h_full().flex_none().overflow_hidden().child(content);
        if self.rail_toggles == 0 {
            return panel.w(px(to)).into_any_element();
        }
        panel
            .with_animation(
                ("side-panel-width", self.rail_toggles),
                gpui::Animation::new(std::time::Duration::from_millis(150)).with_easing(gpui::ease_in_out),
                move |el, t| el.w(px(from + (to - from) * t)),
            )
            .into_any_element()
    }

    /// Every running terminal in this window.
    pub(crate) fn all_terminals(&self) -> Vec<Entity<TerminalSession>> {
        self.terminals
            .values()
            .filter_map(|t| match t {
                TabTerminal::Running { session, .. } => Some(session.clone()),
                TabTerminal::Failed(_) => None,
            })
            .collect()
    }

    /// Tabs whose terminal is running a program other than the shell.
    pub fn running_tab_count(&self, cx: &gpui::App) -> usize {
        self.terminals
            .values()
            .filter(|t| match t {
                TabTerminal::Running { session, .. } => {
                    let s = session.read(cx);
                    s.exit_code().is_none() && s.core().has_foreground_job()
                }
                TabTerminal::Failed(_) => false,
            })
            .count()
    }

    pub(crate) fn toggle_rail(&mut self, cx: &mut Context<Self>) {
        // There is no sidebar with horizontal tabs; its state is kept for switching back.
        if horizontal_tabs(cx) {
            return;
        }
        self.rail = !self.rail;
        self.rail_toggles += 1;
        cx.notify();
    }

    /// ⌥1–9: the n-th tab in sidebar order (1-based).
    fn jump_to(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.session.tabs.get(n - 1).map(|t| t.id) {
            self.activate_tab(tab, window, cx);
        }
    }

    fn move_group_to_new_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(group) = self.session.focused_tab().group {
            self.move_group_out(group, window, cx);
        }
    }

    pub(crate) fn move_group_out(&mut self, group: GroupId, window: &mut Window, cx: &mut Context<Self>) {
        self.close_group_menu(window, cx);
        if self.session.can_extract_group(group) {
            self.apply(Command::ExtractGroup(group), window, cx);
            self.focus_terminal(window, cx);
        }
    }

    /// The focused tab's live folder (from the shell) or its saved one.
    pub(crate) fn focused_cwd(&self, cx: &Context<Self>) -> Option<PathBuf> {
        let tab = self.session.focused_tab();
        self.terminal(tab.id)
            .and_then(|s| s.read(cx).cwd().cloned())
            .or_else(|| Some(tab.cwd.clone()))
    }

    /// Applies "Most tabs on screen" when the setting changes (extra panels are hidden).
    fn sync_max_shown(&mut self, cx: &mut Context<Self>) {
        let wanted = cx
            .try_global::<Settings>()
            .map_or(model::MAX_SHOWN, |s| usize::from(s.tabs.max_on_screen));
        if wanted == self.session.max_shown {
            return;
        }
        let effects = cx.update_global::<SessionStore, _>(|store, _| {
            self.session.apply(Command::SetMaxShown(wanted), &mut store.ids)
        });
        if effects.is_ok_and(|e| !e.is_empty()) {
            SessionStore::update(cx, self.key, &self.session);
        }
    }

    pub(crate) fn session(&self) -> &Session {
        &self.session
    }

    fn diagnostics_shown(cx: &gpui::App) -> bool {
        cx.try_global::<crate::diagnostics::DiagnosticsOverlay>()
            .is_some_and(|o| o.0)
    }

    fn update_diagnostics_refresh(&mut self, cx: &mut Context<Self>) {
        if !Self::diagnostics_shown(cx) {
            self.diag_refresh = None;
            cx.notify();
            return;
        }
        if self.diag_refresh.is_none() {
            self.diag_refresh = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(500))
                        .await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
    }

    /// Per-tab numbers for the diagnostics overlay.
    fn diagnostic_lines(&mut self, cx: &gpui::App) -> Vec<crate::diagnostics::TabLine> {
        let now = std::time::Instant::now();
        let mut lines = Vec::new();
        for tab in &self.session.tabs {
            let Some(session) = self.terminal(tab.id) else {
                continue;
            };
            let core = session.read(cx).core();
            let parsed = core
                .stats()
                .bytes_parsed
                .load(std::sync::atomic::Ordering::Relaxed);
            let (prev, at) = self.diag_prev.get(&tab.id).copied().unwrap_or((parsed, now));
            let secs = now.duration_since(at).as_secs_f64();
            let parse_mb_s = if secs > 0.0 {
                (parsed - prev) as f64 / secs / 1e6
            } else {
                0.0
            };
            self.diag_prev.insert(tab.id, (parsed, now));
            let grid_mb = {
                use term::alacritty_terminal::grid::Dimensions;
                let term = core.term().lock();
                let cells = term.grid().total_lines() * term.columns();
                (cells * std::mem::size_of::<term::alacritty_terminal::term::cell::Cell>()) as f64 / 1e6
            };
            lines.push(crate::diagnostics::TabLine {
                title: display_title(tab),
                parse_mb_s,
                grid_mb,
            });
        }
        lines
    }

    pub(crate) fn terminal(&self, tab: TabId) -> Option<&Entity<TerminalSession>> {
        match self.terminals.get(&tab)? {
            TabTerminal::Running { session, .. } => Some(session),
            TabTerminal::Failed(_) => None,
        }
    }

    /// The view of a tab that is on screen.
    pub(crate) fn view(&self, tab: TabId) -> Option<Entity<TerminalView>> {
        self.views.get(&tab).map(|(view, _)| view.clone())
    }

    /// Why a tab's shell could not start, if it failed.
    pub(crate) fn failure(&self, tab: TabId) -> Option<String> {
        match self.terminals.get(&tab)? {
            TabTerminal::Failed(message) => Some(message.clone()),
            TabTerminal::Running { .. } => None,
        }
    }

    /// Shows a specific tab beside the focused one (sidebar button, ⌘-click).
    pub(crate) fn show_tab_beside(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.apply(Command::ShowBeside(Some(tab)), window, cx);
        self.focus_terminal(window, cx);
    }

    fn focus_direction(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        self.apply(Command::FocusDirection(direction), window, cx);
        self.focus_terminal(window, cx);
    }
}

/// The model's status for a terminal status.
pub(crate) fn tab_status(status: term::status::Status) -> TabStatus {
    match status {
        term::status::Status::Idle => TabStatus::Idle,
        term::status::Status::Running => TabStatus::Running,
        term::status::Status::Done => TabStatus::Done,
        term::status::Status::Error { code } => TabStatus::Error { code },
        term::status::Status::NeedsYou => TabStatus::NeedsYou,
        term::status::Status::Failed => TabStatus::Failed,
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
        let _span = crate::diagnostics::span("workspace_render");
        let horizontal = horizontal_tabs(cx);
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(theme::bg::app()))
            .font_family(theme::font::UI)
            .text_size(px(theme::size::UI_FONT))
            .text_color(rgb(theme::text::primary()))
            .on_action(cx.listener(|ws, _: &crate::OpenSettings, window, cx| ws.open_settings(window, cx)))
            .on_action(cx.listener(Self::new_tab))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::focus_sidebar))
            .on_action(cx.listener(|ws, _: &NewGroup, window, cx| ws.new_group(window, cx)))
            .on_action(
                cx.listener(|ws, _: &ToggleGroupCollapse, window, cx| ws.toggle_focused_group(window, cx)),
            )
            .on_action(cx.listener(|ws, _: &ShowBeside, window, cx| {
                ws.apply(Command::ShowBeside(None), window, cx);
                ws.focus_terminal(window, cx);
            }))
            .on_action(cx.listener(|ws, _: &HideFocusedPanel, window, cx| {
                let tab = ws.session.layout.focused;
                ws.apply(Command::HideFromScreen(tab), window, cx);
                ws.focus_terminal(window, cx);
            }))
            .on_action(cx.listener(|ws, _: &FocusPanelLeft, window, cx| {
                ws.focus_direction(Direction::Left, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &FocusPanelRight, window, cx| {
                ws.focus_direction(Direction::Right, window, cx)
            }))
            .on_action(
                cx.listener(|ws, _: &FocusPanelUp, window, cx| ws.focus_direction(Direction::Up, window, cx)),
            )
            .on_action(cx.listener(|ws, _: &FocusPanelDown, window, cx| {
                ws.focus_direction(Direction::Down, window, cx)
            }))
            .on_action(
                cx.listener(|ws, _: &OpenPalette, window, cx| ws.open_palette(PaletteMode::Main, window, cx)),
            )
            .on_action(cx.listener(|ws, _: &MoveTabToGroup, window, cx| {
                ws.open_palette(PaletteMode::MoveToGroup, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &ShowTabBeside, window, cx| {
                ws.open_palette(PaletteMode::ShowBeside, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &RenameTab, window, cx| {
                let tab = ws.session.layout.focused;
                ws.open_palette(PaletteMode::RenameTab(tab), window, cx)
            }))
            .on_action(cx.listener(|ws, _: &ToggleSidebar, _, cx| ws.toggle_rail(cx)))
            .on_action(cx.listener(|ws, _: &CollapseAllGroups, window, cx| {
                ws.apply(Command::SetAllGroupsCollapsed(true), window, cx)
            }))
            .on_action(
                cx.listener(|ws, _: &MoveGroupToNewWindow, window, cx| {
                    ws.move_group_to_new_window(window, cx)
                }),
            )
            .on_action(
                cx.listener(|_, _: &IncreaseFontSize, _, cx| {
                    crate::settings::change_font_size(Some(1.0), cx)
                }),
            )
            .on_action(
                cx.listener(|_, _: &DecreaseFontSize, _, cx| {
                    crate::settings::change_font_size(Some(-1.0), cx)
                }),
            )
            .on_action(cx.listener(|_, _: &ResetFontSize, _, cx| crate::settings::change_font_size(None, cx)))
            .on_action(cx.listener(|ws, _: &JumpToTab1, window, cx| ws.jump_to(1, window, cx)))
            .on_action(cx.listener(|ws, _: &JumpToTab2, window, cx| ws.jump_to(2, window, cx)))
            .on_action(cx.listener(|ws, _: &JumpToTab3, window, cx| ws.jump_to(3, window, cx)))
            .on_action(cx.listener(|ws, _: &JumpToTab4, window, cx| ws.jump_to(4, window, cx)))
            .on_action(cx.listener(|ws, _: &JumpToTab5, window, cx| ws.jump_to(5, window, cx)))
            .on_action(cx.listener(|ws, _: &JumpToTab6, window, cx| ws.jump_to(6, window, cx)))
            .on_action(cx.listener(|ws, _: &JumpToTab7, window, cx| ws.jump_to(7, window, cx)))
            .on_action(cx.listener(|ws, _: &JumpToTab8, window, cx| ws.jump_to(8, window, cx)))
            .on_action(cx.listener(|ws, _: &JumpToTab9, window, cx| ws.jump_to(9, window, cx)))
            .child(title_bar(TitleBarState {
                shown: self.session.layout.shown.len(),
                max: self.session.max_shown,
                can_show_beside: self.session.can_show_beside(),
                sidebar_toggle: !horizontal,
            }))
            .when(horizontal, |root| {
                root.child(crate::tab_strip::render(self, window, cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(!horizontal, |row| row.child(self.render_side_panel(window, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .map(|area| match &self.settings_screen {
                                Some((screen, _)) => area.child(screen.clone()),
                                None => area.child(tab_area::render(self, window, cx)),
                            })
                            .child(status_bar::render(self, cx)),
                    ),
            )
            .children(crate::tab_menu::render(self, cx))
            .children(crate::palette::render(self, cx))
            .children(crate::hover_card::render(self, window, cx))
            .capture_key_down(cx.listener(|ws, _, _, cx| ws.dismiss_hover(cx)))
            .on_drop(cx.listener(|ws, paths: &gpui::ExternalPaths, window, cx| {
                if let Some(path) = paths
                    .paths()
                    .iter()
                    .find(|p| p.extension().is_some_and(|e| e == "vttconfig"))
                {
                    ws.preview_import(path.clone(), window, cx);
                }
            }))
            .capture_any_mouse_down(cx.listener(|ws, _, _, cx| ws.dismiss_hover(cx)))
            .when(Self::diagnostics_shown(cx), |root| {
                let lines = self.diagnostic_lines(cx);
                root.child(crate::diagnostics::overlay(&lines))
            })
    }
}

/// Tabs are drawn as a strip below the title bar (Settings › Tabs & groups).
pub(crate) fn horizontal_tabs(cx: &gpui::App) -> bool {
    cx.try_global::<Settings>()
        .is_some_and(|s| s.tabs.position == model::settings::TabPosition::Horizontal)
}

/// Sidebar width from Settings › Tabs & groups.
pub(crate) fn sidebar_width(cx: &gpui::App) -> f32 {
    cx.try_global::<Settings>()
        .map(|s| s.tabs.sidebar_width)
        .unwrap_or(theme::size::SIDEBAR)
}

/// Title shown in the sidebar row and title bar.
pub(crate) fn display_title(tab: &model::Tab) -> String {
    let name = tab.display_name().trim();
    if name.is_empty() {
        display_path(&tab.cwd)
    } else {
        name.to_owned()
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
