//! The command palette (⌘K): a 640px popover 96px from the top over a dimmed
//! backdrop. It fuzzy-searches tabs (with their group), groups and commands, and has
//! follow-up modes for "Move tab to group…", "Show a tab beside…" and "Rename tab".

use gpui::{
    AnyElement, AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement, SharedString,
    Styled, Subscription, Window, div, prelude::*, px, rgb,
};
use model::{Command, GroupId, TabDrop, TabId};

use crate::assets::icon;
use crate::fuzzy;
use crate::sidebar::{icon_el, status_icon};
use crate::status_bar::group_hex;
use crate::text_field::{TextField, TextFieldEvent};
use crate::workspace::{Workspace, display_title};
use crate::{CycleGroupFilter, Dismiss, PALETTE_KEY_CONTEXT, SelectNext, SelectPrevious};

/// At most this many results are listed.
const MAX_RESULTS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaletteMode {
    Main,
    MoveToGroup,
    ShowBeside,
    RenameTab(TabId),
    /// "New group" with presets saved: pick a preset or an empty group.
    NewGroup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaletteCommand {
    NewTab,
    NewGroup,
    MoveTabToGroup,
    ShowBeside,
    HideFocused,
    CollapseAll,
    ToggleSidebar,
    RenameTab,
    CloseTab,
    Settings,
}

impl PaletteCommand {
    const ALL: [PaletteCommand; 10] = [
        Self::NewTab,
        Self::NewGroup,
        Self::MoveTabToGroup,
        Self::ShowBeside,
        Self::HideFocused,
        Self::CollapseAll,
        Self::ToggleSidebar,
        Self::RenameTab,
        Self::CloseTab,
        Self::Settings,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::NewTab => "New tab",
            Self::NewGroup => "New group",
            Self::MoveTabToGroup => "Move current tab to group…",
            Self::ShowBeside => "Show a tab beside the current one…",
            Self::HideFocused => "Hide focused tab from screen",
            Self::CollapseAll => "Collapse all groups",
            Self::ToggleSidebar => "Toggle sidebar",
            Self::RenameTab => "Rename tab",
            Self::CloseTab => "Close tab",
            Self::Settings => "Settings",
        }
    }

    fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::NewTab => Some("⌘T"),
            Self::MoveTabToGroup => Some("⌘G"),
            Self::ShowBeside => Some("⌘D"),
            Self::HideFocused => Some("⌘⇧W"),
            Self::ToggleSidebar => Some("⌘B"),
            Self::CloseTab => Some("⌘W"),
            Self::Settings => Some("⌘,"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaletteItem {
    Tab(TabId),
    Group(GroupId),
    Command(PaletteCommand),
    /// In "move to group" mode: a group, or `None` for "Ungrouped".
    MoveTo(Option<GroupId>),
    /// In "move to group" mode: a new group holding the focused tab.
    MoveToNewGroup,
    /// In "new group" mode: preset `Some(index)`, or `None` for an empty group.
    Preset(Option<usize>),
}

pub(crate) struct Palette {
    pub mode: PaletteMode,
    pub query: Entity<TextField>,
    pub selected: usize,
    pub group_filter: Option<GroupId>,
    _events: Subscription,
}

struct Row {
    item: PaletteItem,
    label: String,
    /// Extra text that is searched too (e.g. the group name).
    search_extra: String,
    group: Option<(String, u32)>,
    hint: Option<&'static str>,
}

/// Every candidate for the current mode, before filtering by the query.
fn candidates(
    ws: &Workspace,
    mode: PaletteMode,
    filter: Option<GroupId>,
    presets: &[model::settings::GroupPreset],
) -> Vec<Row> {
    let s = &ws.session;
    let group_info = |g: Option<GroupId>| {
        g.and_then(|g| s.group(g))
            .map(|g| (g.name.clone(), group_hex(g.color)))
    };
    let tab_row = |t: &model::Tab| Row {
        item: PaletteItem::Tab(t.id),
        label: display_title(t),
        search_extra: group_info(t.group).map(|g| g.0).unwrap_or_default(),
        group: group_info(t.group),
        hint: None,
    };
    match mode {
        PaletteMode::Main => {
            let mut rows: Vec<Row> = s
                .tabs
                .iter()
                .filter(|t| filter.is_none() || t.group == filter)
                .map(tab_row)
                .collect();
            if filter.is_none() {
                rows.extend(s.groups.iter().map(|g| Row {
                    item: PaletteItem::Group(g.id),
                    label: format!("{} — group", g.name),
                    search_extra: String::new(),
                    group: Some((g.name.clone(), group_hex(g.color))),
                    hint: None,
                }));
                rows.extend(PaletteCommand::ALL.into_iter().map(|c| Row {
                    item: PaletteItem::Command(c),
                    label: c.label().to_owned(),
                    search_extra: String::new(),
                    group: None,
                    hint: c.shortcut(),
                }));
            }
            rows
        }
        PaletteMode::MoveToGroup => {
            let current = s.focused_tab().group;
            let mut rows: Vec<Row> = s
                .groups
                .iter()
                .filter(|g| Some(g.id) != current)
                .map(|g| Row {
                    item: PaletteItem::MoveTo(Some(g.id)),
                    label: g.name.clone(),
                    search_extra: String::new(),
                    group: Some((g.name.clone(), group_hex(g.color))),
                    hint: None,
                })
                .collect();
            if current.is_some() {
                rows.push(Row {
                    item: PaletteItem::MoveTo(None),
                    label: "Ungrouped".into(),
                    search_extra: String::new(),
                    group: None,
                    hint: None,
                });
            }
            rows.push(Row {
                item: PaletteItem::MoveToNewGroup,
                label: "New group".into(),
                search_extra: String::new(),
                group: None,
                hint: None,
            });
            rows
        }
        PaletteMode::ShowBeside => s.tabs.iter().filter(|t| !s.is_shown(t.id)).map(tab_row).collect(),
        PaletteMode::RenameTab(_) => Vec::new(),
        PaletteMode::NewGroup => {
            let mut rows = vec![Row {
                item: PaletteItem::Preset(None),
                label: "Empty group".into(),
                search_extra: String::new(),
                group: None,
                hint: None,
            }];
            rows.extend(presets.iter().enumerate().map(|(i, p)| {
                Row {
                    item: PaletteItem::Preset(Some(i)),
                    label: p.name.clone(),
                    search_extra: p
                        .folder
                        .as_ref()
                        .map(|f| f.display().to_string())
                        .unwrap_or_default(),
                    group: Some((p.name.clone(), group_hex(p.color))),
                    hint: None,
                }
            }));
            rows
        }
    }
}

fn results(ws: &Workspace, palette: &Palette, cx: &Context<Workspace>) -> Vec<Row> {
    let presets = cx
        .try_global::<crate::settings::Settings>()
        .map(|s| s.tabs.group_presets.clone())
        .unwrap_or_default();
    let mut rows = candidates(ws, palette.mode, palette.group_filter, &presets);
    let haystacks: Vec<String> = rows
        .iter()
        .map(|r| format!("{} {}", r.label, r.search_extra))
        .collect();
    let order = fuzzy::rank(palette.query.read(cx).text(), &haystacks);
    let mut out = Vec::with_capacity(order.len().min(MAX_RESULTS));
    // Take rows in ranked order without cloning.
    let mut slots: Vec<Option<Row>> = rows.drain(..).map(Some).collect();
    for i in order.into_iter().take(MAX_RESULTS) {
        if let Some(row) = slots[i].take() {
            out.push(row);
        }
    }
    out
}

/// The palette's current results, for tests and the workspace.
pub(crate) fn result_items(ws: &Workspace, cx: &Context<Workspace>) -> Vec<PaletteItem> {
    ws.palette
        .as_ref()
        .map(|p| results(ws, p, cx).into_iter().map(|r| r.item).collect())
        .unwrap_or_default()
}

impl Workspace {
    pub(crate) fn open_palette(&mut self, mode: PaletteMode, window: &mut Window, cx: &mut Context<Self>) {
        let (initial, placeholder) = match mode {
            PaletteMode::Main => (String::new(), "Search tabs, groups and commands"),
            PaletteMode::MoveToGroup => (String::new(), "Move the current tab to…"),
            PaletteMode::ShowBeside => (String::new(), "Show beside the current tab…"),
            PaletteMode::NewGroup => (String::new(), "New group from a preset…"),
            PaletteMode::RenameTab(tab) => (
                self.session
                    .tab(tab)
                    .map(|t| t.custom_title.clone().unwrap_or_else(|| display_title(t)))
                    .unwrap_or_default(),
                "Tab name (empty uses the program's title)",
            ),
        };
        let query = cx.new(|cx| TextField::new(initial, placeholder, cx));
        let events = cx.subscribe_in(
            &query,
            window,
            |ws, _, event: &TextFieldEvent, window, cx| match event {
                TextFieldEvent::Changed(_) => {
                    if let Some(p) = ws.palette.as_mut() {
                        p.selected = 0;
                    }
                    cx.notify();
                }
                TextFieldEvent::Confirmed(text) => ws.confirm_palette(text.clone(), window, cx),
                TextFieldEvent::Cancelled => ws.close_palette(window, cx),
            },
        );
        query.update(cx, |f, cx| f.focus_and_select_all(window, cx));
        self.group_menu = None;
        self.palette = Some(Palette {
            mode,
            query,
            selected: 0,
            group_filter: None,
            _events: events,
        });
        cx.notify();
    }

    pub(crate) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            self.focus_terminal(window, cx);
            cx.notify();
        }
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = result_items(self, cx).len();
        if let Some(p) = self.palette.as_mut()
            && count > 0
        {
            p.selected = (p.selected as isize + delta).rem_euclid(count as isize) as usize;
            cx.notify();
        }
    }

    fn cycle_group_filter(&mut self, cx: &mut Context<Self>) {
        let groups: Vec<GroupId> = self.session.groups.iter().map(|g| g.id).collect();
        if let Some(p) = self.palette.as_mut().filter(|p| p.mode == PaletteMode::Main) {
            p.group_filter = match p.group_filter.and_then(|g| groups.iter().position(|x| *x == g)) {
                None if !groups.is_empty() => Some(groups[0]),
                Some(i) if i + 1 < groups.len() => Some(groups[i + 1]),
                _ => None,
            };
            p.selected = 0;
            cx.notify();
        }
    }

    fn confirm_palette(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.palette.as_ref() else { return };
        if let PaletteMode::RenameTab(tab) = p.mode {
            self.close_palette(window, cx);
            self.apply(
                Command::RenameTab {
                    tab,
                    name: Some(text),
                },
                window,
                cx,
            );
            return;
        }
        let items = result_items(self, cx);
        let Some(item) = items.get(p.selected.min(items.len().saturating_sub(1))).copied() else {
            return;
        };
        self.run_palette_item(item, window, cx);
    }

    pub(crate) fn run_palette_item(
        &mut self,
        item: PaletteItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self.session.layout.focused;
        // Commands that switch to another palette mode keep it open.
        match item {
            PaletteItem::Command(PaletteCommand::MoveTabToGroup) => {
                return self.open_palette(PaletteMode::MoveToGroup, window, cx);
            }
            PaletteItem::Command(PaletteCommand::ShowBeside) => {
                return self.open_palette(PaletteMode::ShowBeside, window, cx);
            }
            PaletteItem::Command(PaletteCommand::RenameTab) => {
                return self.open_palette(PaletteMode::RenameTab(focused), window, cx);
            }
            _ => {}
        }
        let mode = self.palette.as_ref().map(|p| p.mode);
        self.close_palette(window, cx);
        match item {
            PaletteItem::Tab(tab) if mode == Some(PaletteMode::ShowBeside) => {
                self.show_tab_beside(tab, window, cx)
            }
            PaletteItem::Tab(tab) => self.activate_tab(tab, window, cx),
            PaletteItem::Group(group) => {
                self.set_group_collapsed(group, false, window, cx);
                let first = self.session.group_tabs(group).next().map(|t| t.id);
                if let Some(first) = first {
                    self.activate_tab(first, window, cx);
                }
            }
            PaletteItem::MoveTo(Some(group)) => self.apply(
                Command::MoveTab {
                    tab: focused,
                    to: TabDrop::IntoGroup(group),
                },
                window,
                cx,
            ),
            PaletteItem::MoveTo(None) => self.apply(
                Command::MoveTab {
                    tab: focused,
                    to: TabDrop::UngroupedEnd,
                },
                window,
                cx,
            ),
            PaletteItem::Preset(index) => self.new_group_from_preset(index, window, cx),
            PaletteItem::MoveToNewGroup => {
                let cwd = self.focused_cwd(cx).unwrap_or_else(crate::store::home_dir);
                self.apply(
                    Command::NewGroup {
                        tabs: vec![focused],
                        cwd,
                    },
                    window,
                    cx,
                );
            }
            PaletteItem::Command(command) => {
                let action: Box<dyn gpui::Action> = match command {
                    PaletteCommand::NewTab => Box::new(crate::NewTab),
                    PaletteCommand::NewGroup => Box::new(crate::NewGroup),
                    PaletteCommand::HideFocused => Box::new(crate::HideFocusedPanel),
                    PaletteCommand::CollapseAll => Box::new(crate::CollapseAllGroups),
                    PaletteCommand::ToggleSidebar => Box::new(crate::ToggleSidebar),
                    PaletteCommand::CloseTab => Box::new(crate::CloseTab),
                    PaletteCommand::Settings => Box::new(crate::OpenSettings),
                    PaletteCommand::MoveTabToGroup
                    | PaletteCommand::ShowBeside
                    | PaletteCommand::RenameTab => return,
                };
                window.dispatch_action(action, cx);
            }
        }
    }
}

pub(crate) fn render(ws: &Workspace, cx: &mut Context<Workspace>) -> Option<AnyElement> {
    let palette = ws.palette.as_ref()?;
    let rows = results(ws, palette, cx);
    let selected = palette.selected.min(rows.len().saturating_sub(1));
    let filter = palette.group_filter.and_then(|g| ws.session.group(g));
    let title = match palette.mode {
        PaletteMode::Main => None,
        PaletteMode::MoveToGroup => Some("Move tab to group"),
        PaletteMode::ShowBeside => Some("Show beside"),
        PaletteMode::RenameTab(_) => Some("Rename tab"),
        PaletteMode::NewGroup => Some("New group"),
    };

    let list = rows.into_iter().enumerate().map(|(i, row)| {
        let item = row.item;
        let leading: AnyElement = match item {
            PaletteItem::Tab(t) => status_icon(ws.session.tab(t).map(|t| t.status).unwrap_or_default()),
            PaletteItem::Group(_) | PaletteItem::MoveTo(Some(_)) => {
                icon_el(icon::FOLDER, theme::text::muted(), 14.).into_any_element()
            }
            PaletteItem::MoveTo(None) => icon_el(icon::PROMPT, theme::text::muted(), 14.).into_any_element(),
            PaletteItem::MoveToNewGroup | PaletteItem::Preset(_) => {
                icon_el(icon::FOLDER_PLUS, theme::text::muted(), 14.).into_any_element()
            }
            PaletteItem::Command(_) => icon_el(icon::SEARCH, theme::text::faint(), 14.).into_any_element(),
        };
        div()
            .id(("palette-row", i))
            .h(px(34.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(theme::radius::TAB))
            .when(i == selected, |d| d.bg(rgb(theme::selection::focused_tab())))
            .hover(|s| s.bg(rgb(theme::selection::shown_tab())))
            .cursor_pointer()
            .on_click(cx.listener(move |ws, _, window, cx| ws.run_palette_item(item, window, cx)))
            .child(leading)
            .child(div().flex_1().min_w_0().truncate().child(row.label))
            .when_some(
                row.group.filter(|_| matches!(item, PaletteItem::Tab(_))),
                |d, (name, colour)| {
                    d.child(
                        div()
                            .flex_none()
                            .px(px(6.))
                            .rounded(px(4.))
                            .bg(rgb(colour))
                            .text_size(px(theme::size::UI_FONT_SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::GroupColorToken::CHIP_TEXT))
                            .child(name),
                    )
                },
            )
            .when_some(row.hint, |d, hint| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(theme::size::UI_FONT_SMALL))
                        .text_color(rgb(theme::text::faint()))
                        .child(hint),
                )
            })
    });

    let panel = div()
        .id("palette")
        .key_context(PALETTE_KEY_CONTEXT)
        .occlude()
        .on_action(cx.listener(|ws, _: &SelectPrevious, _, cx| ws.move_selection(-1, cx)))
        .on_action(cx.listener(|ws, _: &SelectNext, _, cx| ws.move_selection(1, cx)))
        .on_action(cx.listener(|ws, _: &CycleGroupFilter, _, cx| ws.cycle_group_filter(cx)))
        .on_action(cx.listener(|ws, _: &Dismiss, window, cx| ws.close_palette(window, cx)))
        .on_mouse_down_out(cx.listener(|ws, _, window, cx| ws.close_palette(window, cx)))
        .w(px(640.))
        .max_w_full()
        .p(px(8.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .rounded(px(theme::radius::POPOVER))
        .bg(rgb(theme::bg::popover()))
        .border_1()
        .border_color(rgb(theme::border::popover()))
        .shadow_lg()
        .when_some(title, |d, title| {
            d.child(
                div()
                    .px(px(10.))
                    .pt(px(4.))
                    .text_size(px(theme::size::UI_FONT_SMALL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme::text::faint()))
                    .child(title),
            )
        })
        .child(
            div()
                .h(px(40.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(theme::radius::SEARCH))
                .bg(rgb(theme::bg::input()))
                .border_1()
                .border_color(rgb(theme::border::control()))
                .child(icon_el(icon::SEARCH, theme::text::muted(), 15.))
                .child(div().flex_1().child(palette.query.clone()))
                .when_some(filter, |d, g| {
                    d.child(
                        div()
                            .flex_none()
                            .px(px(6.))
                            .rounded(px(4.))
                            .bg(rgb(group_hex(g.color)))
                            .text_size(px(theme::size::UI_FONT_SMALL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::GroupColorToken::CHIP_TEXT))
                            .child(SharedString::from(g.name.clone())),
                    )
                }),
        )
        .children(list)
        .when(palette.mode == PaletteMode::Main, |d| {
            d.child(
                div()
                    .px(px(10.))
                    .pt(px(4.))
                    .text_size(px(theme::size::UI_FONT_SMALL))
                    .text_color(rgb(theme::text::faint()))
                    .child("↑↓ to move · Enter to open · Tab to filter by group · Esc to close · ⌥1–9 jumps to a tab"),
            )
        });

    Some(
        div()
            .id("palette-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(gpui::hsla(0., 0., 0., 0.45))
            // Block hover and clicks underneath, so tooltips there hide.
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(96.))
            .child(panel)
            .into_any_element(),
    )
}
