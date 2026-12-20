//! The 280px vertical tab sidebar: search button, groups (header + indented tabs
//! joined by a line in the group colour), ungrouped tabs, and the footer.
//! Supports drag and drop and full keyboard navigation.

use gpui::{
    AnimationExt as _, AnyElement, Context, DragMoveEvent, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Transformation,
    Window, div, prelude::*, px, radians, rgb, svg,
};
use model::{Group, GroupId, Tab, TabDrop, TabId, TabStatus};

use crate::assets::icon;
use crate::status_bar::group_hex;
use crate::workspace::{DropHint, SidebarItem, Workspace, display_path, display_title};
use crate::{
    NewGroup, NewTab, SIDEBAR_KEY_CONTEXT, SidebarCancel, SidebarCollapse, SidebarConfirm, SidebarExpand,
    SidebarNext, SidebarPrevious, group_menu,
};

/// A tab being dragged in the sidebar.
#[derive(Clone, Debug)]
pub struct DraggedTab {
    pub tab: TabId,
    pub title: SharedString,
    pub group: Option<GroupId>,
}

/// A group (by its header) being dragged in the sidebar.
#[derive(Clone, Debug)]
pub struct DraggedGroup {
    pub group: GroupId,
    pub name: SharedString,
    pub color: u32,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        drag_ghost(self.title.clone(), None)
    }
}

impl Render for DraggedGroup {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        drag_ghost(self.name.clone(), Some(self.color))
    }
}

fn drag_ghost(label: SharedString, chip: Option<u32>) -> impl IntoElement {
    div()
        .w(px(240.))
        .h(px(theme::size::TAB_ROW))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(theme::radius::TAB))
        .bg(rgb(theme::bg::popover()))
        .border_1()
        .border_color(rgb(theme::border::popover()))
        .shadow_md()
        .opacity(0.92)
        .font_family(theme::font::UI)
        .text_size(px(theme::size::UI_FONT))
        .text_color(rgb(theme::text::primary()))
        .map(|row| match chip {
            Some(colour) => row.child(chip_el(label, colour)),
            None => row
                .child(icon_el(icon::PROMPT, theme::status::idle(), 14.))
                .child(label),
        })
}

pub(crate) fn render(
    workspace: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let sidebar_focused = workspace.sidebar_focus.is_focused(window);
    let cursor = if sidebar_focused {
        workspace.sidebar_cursor
    } else {
        None
    };
    let dragging = cx.has_active_drag();
    let hint = if dragging { workspace.drop_hint } else { None };
    let session = &workspace.session;
    let mut list: Vec<AnyElement> = Vec::new();

    for group in &session.groups {
        list.push(group_header(workspace, group, cursor, hint, window, cx).into_any_element());
        if !group.collapsed {
            let rows: Vec<AnyElement> = session
                .group_tabs(group.id)
                .map(|tab| tab_row(workspace, tab, cursor, hint, cx).into_any_element())
                .collect();
            list.push(
                div()
                    .ml(px(20.))
                    .mr(px(8.))
                    .pl(px(2.))
                    .border_l_2()
                    .border_color(rgb(group_hex(group.color)))
                    .children(rows)
                    .into_any_element(),
            );
        }
    }

    let ungrouped: Vec<&Tab> = session.tabs.iter().filter(|t| t.group.is_none()).collect();
    if !ungrouped.is_empty() || dragging {
        list.push(ungrouped_label(cx).into_any_element());
    }
    for tab in ungrouped {
        list.push(
            div()
                .mx(px(8.))
                .child(tab_row(workspace, tab, cursor, hint, cx))
                .into_any_element(),
        );
        if let Some(offer) = workspace.group_offer.filter(|o| o.dropped == tab.id) {
            list.push(group_offer(offer.target, offer.dropped, cx).into_any_element());
        }
    }

    div()
        .id("sidebar")
        .key_context(SIDEBAR_KEY_CONTEXT)
        .track_focus(&workspace.sidebar_focus)
        .on_action(cx.listener(|ws, _: &SidebarPrevious, _, cx| move_cursor(ws, -1, cx)))
        .on_action(cx.listener(|ws, _: &SidebarNext, _, cx| move_cursor(ws, 1, cx)))
        .on_action(cx.listener(confirm))
        .on_action(cx.listener(cancel))
        .on_action(cx.listener(expand))
        .on_action(cx.listener(collapse))
        .w(px(crate::workspace::sidebar_width(cx)))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .bg(rgb(theme::bg::sidebar()))
        .border_r_1()
        .border_color(rgb(theme::border::divider()))
        .child(search_button())
        .child(
            div()
                .id("tab-list")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .on_scroll(cx.listener(|ws, _, _, cx| ws.dismiss_hover(cx)))
                .children(list)
                .child(end_drop_zone(cx)),
        )
        .child(footer(cx))
}

fn search_button() -> impl IntoElement {
    div()
        .id("search-tabs")
        .m(px(10.))
        .h(px(32.))
        .px(px(10.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .rounded(px(theme::radius::SEARCH))
        .bg(rgb(theme::bg::input()))
        .border_1()
        .border_color(rgb(theme::border::control()))
        .text_color(rgb(theme::text::muted()))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(theme::border::popover())))
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::OpenPalette), cx))
        .child(icon_el(icon::SEARCH, theme::text::muted(), 14.))
        .child(div().flex_1().child("Search tabs"))
        .child(
            div()
                .text_size(px(theme::size::UI_FONT_SMALL))
                .text_color(rgb(theme::text::faint()))
                .child("⌘K"),
        )
}

/// A 2px line showing where a dragged item will land.
fn drop_line(top: bool) -> impl IntoElement {
    div()
        .absolute()
        .left_0()
        .right_0()
        .h(px(2.))
        .map(|d| if top { d.top(px(-1.)) } else { d.bottom(px(-1.)) })
        .rounded_full()
        .bg(rgb(theme::GroupColorToken::Blue.hex()))
}

fn chip_el(name: SharedString, colour: u32) -> impl IntoElement {
    div()
        .flex_none()
        .max_w(px(120.))
        .truncate()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(4.))
        .bg(rgb(colour))
        .text_size(px(theme::size::UI_FONT_SMALL))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::GroupColorToken::CHIP_TEXT))
        .child(name)
}

fn group_header(
    workspace: &Workspace,
    group: &Group,
    cursor: Option<SidebarItem>,
    hint: Option<DropHint>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let id = group.id;
    let colour = group_hex(group.color);
    let signals = crate::settings::group_signals(&workspace.session, id, cx);
    let keyboard_cursor = cursor == Some(SidebarItem::Group(id));
    let name: SharedString = if group.name.is_empty() {
        "Group".into()
    } else {
        group.name.clone().into()
    };
    let dragged = DraggedGroup {
        group: id,
        name: name.clone(),
        color: colour,
    };
    let hint_line = match hint {
        Some(DropHint::Group { before: Some(b) }) if b == id => Some(true),
        _ => None,
    };
    let menu_open = workspace.group_menu.as_ref().is_some_and(|m| m.group == id);
    let chevron = svg()
        .path(icon::CHEVRON)
        .size(px(12.))
        .flex_none()
        .text_color(rgb(theme::text::muted()))
        .when(group.collapsed, |s| {
            s.with_transformation(Transformation::rotate(radians(-std::f32::consts::FRAC_PI_2)))
        });
    let collapsed_badges = group.collapsed.then(|| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .when(signals.needs_you, |d| {
                d.child(
                    div()
                        .debug_selector(move || format!("group-needs-you-{}", id.0))
                        .child(icon_el(icon::NEEDS_YOU, theme::status::bell(), 13.)),
                )
            })
            .when(signals.bell, |d| {
                d.child(icon_el(icon::BELL, theme::status::bell(), 13.))
            })
            .when(signals.error, |d| {
                d.child(icon_el(icon::ERROR, theme::status::error(), 13.))
            })
            .child(
                crate::count_badge::count_badge(format!("group-count-{}", id.0), signals.tabs)
                    .debug_selector(move || format!("group-count-{}", id.0)),
            )
    });

    div()
        .relative()
        .mx(px(8.))
        .mt(px(6.))
        .child(
            div()
                .id(("group", id.0))
                .debug_selector(|| format!("group-{}", id.0))
                .h(px(theme::size::TAB_ROW))
                .px(px(6.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(theme::radius::TAB))
                .border_1()
                .border_color(focus_ring(keyboard_cursor))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::selection::shown_tab())))
                .drag_over::<DraggedTab>(|s, _, _, _| s.bg(rgb(theme::selection::focused_tab())))
                .on_click(cx.listener(move |ws, _, window, cx| ws.toggle_group(id, window, cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |ws, _, window, cx| ws.open_group_menu(id, window, cx)),
                )
                .on_drag(dragged, |d: &DraggedGroup, _, _, cx| cx.new(|_| d.clone()))
                .on_drag_move::<DraggedGroup>(cx.listener(
                    move |ws, e: &DragMoveEvent<DraggedGroup>, _, cx| {
                        if e.bounds.contains(&e.event.position) {
                            let top = e.event.position.y < e.bounds.center().y;
                            let before = if top { Some(id) } else { ws.group_after(id) };
                            ws.set_drop_hint(Some(DropHint::Group { before }), cx);
                        }
                    },
                ))
                .on_drop(cx.listener(move |ws, d: &DraggedTab, window, cx| {
                    ws.drop_tab(d, TabDrop::IntoGroup(id), window, cx)
                }))
                .on_drop(
                    cx.listener(move |ws, d: &DraggedGroup, window, cx| {
                        ws.drop_group(d, Some(id), window, cx)
                    }),
                )
                .child(chevron)
                .child(chip_el(name, colour))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(theme::font::TERMINAL)
                        .text_size(px(theme::size::UI_FONT_SMALL))
                        .text_color(rgb(theme::text::faint()))
                        .child(display_path(&group.cwd)),
                )
                .children(collapsed_badges)
                .child(
                    div()
                        .id(("group-more", id.0))
                        .flex_none()
                        .size(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(theme::radius::BUTTON))
                        .text_color(rgb(theme::text::muted()))
                        .hover(|s| s.bg(rgb(theme::selection::focused_tab())))
                        .when(!menu_open, |d| {
                            d.tooltip(|window, cx| crate::tooltip::Tooltip::text("Group options", window, cx))
                        })
                        .on_click(cx.listener(move |ws, _, window, cx| {
                            cx.stop_propagation();
                            ws.open_group_menu(id, window, cx);
                        }))
                        .child(icon_el(icon::MORE, theme::text::muted(), 14.)),
                ),
        )
        .when_some(hint_line, |d, top| d.child(drop_line(top)))
        .when(menu_open, |d| {
            d.child(group_menu::render(workspace, id, window, cx))
        })
}

fn focus_ring(on: bool) -> gpui::Hsla {
    if on {
        rgb(theme::GroupColorToken::Blue.hex()).into()
    } else {
        gpui::transparent_black()
    }
}

fn ungrouped_label(cx: &mut Context<Workspace>) -> impl IntoElement {
    div()
        .id("ungrouped-label")
        .mx(px(8.))
        .px(px(8.))
        .pt(px(12.))
        .pb(px(4.))
        .rounded(px(theme::radius::TAB))
        .text_size(px(theme::size::UI_FONT_SMALL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(theme::text::faint()))
        .drag_over::<DraggedTab>(|s, _, _, _| s.bg(rgb(theme::selection::shown_tab())))
        .on_drop(
            cx.listener(|ws, d: &DraggedTab, window, cx| ws.drop_tab(d, TabDrop::UngroupedStart, window, cx)),
        )
        .child("Ungrouped")
}

/// Empty space under the list: drop here to move a tab to the end, or a group last.
fn end_drop_zone(cx: &mut Context<Workspace>) -> impl IntoElement {
    div()
        .id("sidebar-end")
        .flex_1()
        .min_h(px(32.))
        .on_drop(
            cx.listener(|ws, d: &DraggedTab, window, cx| ws.drop_tab(d, TabDrop::UngroupedEnd, window, cx)),
        )
        .on_drop(cx.listener(|ws, d: &DraggedGroup, window, cx| ws.drop_group(d, None, window, cx)))
}

fn tab_row(
    workspace: &Workspace,
    tab: &Tab,
    cursor: Option<SidebarItem>,
    hint: Option<DropHint>,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let layout = &workspace.session.layout;
    let id = tab.id;
    let focused = layout.focused == id;
    let shown = layout.shown.contains(&id);
    let background = if focused {
        Some(theme::selection::focused_tab())
    } else if shown {
        Some(theme::selection::shown_tab())
    } else {
        None
    };
    let meta = match tab.status {
        TabStatus::Error { code } => Some((format!("exit {code}"), theme::status::error_text())),
        TabStatus::NeedsYou => Some(("needs you".to_owned(), theme::status::bell())),
        _ => None,
    };
    let title: SharedString = display_title(tab).into();
    // Slot number 1–4 when more than one tab is on screen.
    let slot = (layout.shown.len() > 1)
        .then(|| layout.shown.iter().position(|t| *t == id))
        .flatten();
    let can_show_beside = !shown && layout.shown.len() < workspace.session.max_shown;
    let show_status = crate::settings::status_icons(cx);
    let accent = crate::tab_area::accent_for(workspace, id);
    let row_group: SharedString = format!("tab-row-{}", id.0).into();
    let dragged = DraggedTab {
        tab: id,
        title: title.clone(),
        group: tab.group,
    };
    let hint_line = match hint {
        Some(DropHint::Tab(TabDrop::Before(t))) if t == id => Some(true),
        Some(DropHint::Tab(TabDrop::After(t))) if t == id => Some(false),
        _ => None,
    };
    div()
        .relative()
        .child(
            div()
                .id(("tab", id.0))
                .debug_selector(|| format!("tab-{}", id.0))
                .h(px(theme::size::TAB_ROW))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(theme::radius::TAB))
                .border_1()
                .border_color(focus_ring(cursor == Some(SidebarItem::Tab(id))))
                .when_some(background, |row, bg| row.bg(rgb(bg)))
                .when(!focused, |row| {
                    row.hover(|s| s.bg(rgb(theme::selection::shown_tab())))
                })
                .cursor_pointer()
                .group(row_group.clone())
                .aria_label(SharedString::from(display_title(tab)))
                .aria_description(SharedString::from(crate::hover_card::describe(workspace, id, cx)))
                .on_hover(cx.listener(move |ws, hovered: &bool, window, cx| {
                    let anchor = crate::hover_card::beside(crate::workspace::sidebar_width(cx), window);
                    ws.hover_tab(id, *hovered, anchor, cx);
                }))
                .on_click(cx.listener(move |ws, event: &gpui::ClickEvent, window, cx| {
                    if event.modifiers().platform {
                        ws.show_tab_beside(id, window, cx);
                    } else {
                        ws.activate_tab(id, window, cx);
                    }
                }))
                .on_drag(dragged, |d: &DraggedTab, _, _, cx| cx.new(|_| d.clone()))
                .on_drag_move::<DraggedTab>(cx.listener(move |ws, e: &DragMoveEvent<DraggedTab>, _, cx| {
                    if e.bounds.contains(&e.event.position) {
                        let top = e.event.position.y < e.bounds.center().y;
                        let target = if top {
                            TabDrop::Before(id)
                        } else {
                            TabDrop::After(id)
                        };
                        ws.set_drop_hint(Some(DropHint::Tab(target)), cx);
                    }
                }))
                .on_drop(cx.listener(move |ws, d: &DraggedTab, window, cx| {
                    ws.drop_tab(d, TabDrop::Before(id), window, cx)
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |ws, e: &gpui::MouseDownEvent, _, cx| {
                        ws.open_tab_menu(id, e.position, cx)
                    }),
                )
                .when(show_status, |row| row.child(status_icon(tab.status)))
                .child(match workspace.renaming.as_ref().filter(|r| r.tab == id) {
                    // Editing the name in place: Enter saves, Esc cancels.
                    Some(rename) => div()
                        .flex_1()
                        .min_w_0()
                        .px(px(4.))
                        .rounded(px(4.))
                        .bg(rgb(theme::bg::input()))
                        .border_1()
                        .border_color(rgb(theme::GroupColorToken::Blue.hex()))
                        .on_mouse_down_out(cx.listener(|ws, _, _, cx| ws.cancel_rename(cx)))
                        .child(rename.field.clone()),
                    None => div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(if focused {
                            theme::text::primary()
                        } else {
                            theme::text::secondary()
                        }))
                        .child(title),
                })
                .when(tab.claude, |row| row.child(claude_badge()))
                .when_some(meta, |row, (text, colour)| {
                    row.child(
                        div()
                            .flex_none()
                            .text_size(px(theme::size::UI_FONT_SMALL))
                            .text_color(rgb(colour))
                            .child(text),
                    )
                })
                .when_some(slot, |row, slot| {
                    let badge = div()
                        .flex_none()
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .text_size(px(theme::size::UI_FONT_SMALL))
                        .font_weight(FontWeight::SEMIBOLD);
                    row.child(
                        if focused {
                            badge
                                .bg(rgb(accent))
                                .text_color(rgb(theme::GroupColorToken::CHIP_TEXT))
                        } else {
                            badge
                                .border_1()
                                .border_color(rgb(theme::border::control()))
                                .text_color(rgb(theme::text::muted()))
                        }
                        .child((slot + 1).to_string()),
                    )
                })
                .when(can_show_beside, |row| {
                    row.child(
                        div()
                            .id(("show-beside", id.0))
                            .flex_none()
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::radius::BUTTON))
                            .opacity(0.)
                            .group_hover(row_group.clone(), |s| s.opacity(1.))
                            .hover(|s| s.bg(rgb(theme::selection::focused_tab())))
                            .tooltip(|window, cx| {
                                crate::tooltip::Tooltip::text("Show beside (⌘-click)", window, cx)
                            })
                            .on_click(cx.listener(move |ws, _, window, cx| {
                                cx.stop_propagation();
                                ws.show_tab_beside(id, window, cx);
                            }))
                            .child(icon_el(icon::SPLIT, theme::text::muted(), 13.)),
                    )
                })
                .child(
                    // Close this tab (and its process), like ⌘W. Always shown on the
                    // focused row, on hover for the others.
                    div()
                        .id(("close-tab", id.0))
                        .debug_selector(move || format!("close-tab-{}", id.0))
                        .flex_none()
                        .size(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(theme::radius::BUTTON))
                        .when(!focused, |d| {
                            d.opacity(0.).group_hover(row_group.clone(), |s| s.opacity(1.))
                        })
                        .hover(|s| s.bg(rgb(theme::selection::focused_tab())))
                        .tooltip(|window, cx| crate::tooltip::Tooltip::text("Close tab", window, cx))
                        .on_click(cx.listener(move |ws, _, window, cx| {
                            cx.stop_propagation();
                            ws.request_close_tab(id, window, cx);
                        }))
                        .child(icon_el(icon::CLOSE, theme::text::muted(), 12.)),
                ),
        )
        .when_some(hint_line, |d, top| d.child(drop_line(top)))
}

/// Shown under a tab that was dropped next to another ungrouped tab.
fn group_offer(target: TabId, dropped: TabId, cx: &mut Context<Workspace>) -> impl IntoElement {
    div()
        .mx(px(8.))
        .my(px(4.))
        .p(px(6.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(theme::radius::SEARCH))
        .bg(rgb(theme::bg::popover()))
        .border_1()
        .border_color(rgb(theme::border::popover()))
        .text_size(px(theme::size::UI_FONT_SMALL))
        .text_color(rgb(theme::text::secondary()))
        .child(div().flex_1().child("Group these two tabs?"))
        .child(
            div()
                .id("offer-create-group")
                .px(px(8.))
                .py(px(3.))
                .rounded(px(theme::radius::BUTTON))
                .bg(rgb(theme::GroupColorToken::Blue.hex()))
                .text_color(rgb(theme::GroupColorToken::CHIP_TEXT))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .on_click(cx.listener(move |ws, _, window, cx| {
                    ws.create_group_from(vec![target, dropped], window, cx)
                }))
                .child("Create group"),
        )
        .child(
            div()
                .id("offer-dismiss")
                .tooltip(|window, cx| crate::tooltip::Tooltip::text("Dismiss", window, cx))
                .size(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(theme::radius::BUTTON))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::selection::focused_tab())))
                .on_click(cx.listener(|ws, _, _, cx| {
                    ws.group_offer = None;
                    cx.notify();
                }))
                .child(icon_el(icon::CLOSE, theme::text::muted(), 12.)),
        )
}

/// Every status has its own shape as well as its own colour.
pub(crate) fn status_icon(status: TabStatus) -> AnyElement {
    let frame = || {
        div()
            .size(px(16.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
    };
    match status {
        // Pulses while running; GPUI shows it steady when "Reduce motion" is on.
        TabStatus::Running => frame()
            .child(
                div()
                    .size(px(8.))
                    .rounded_full()
                    .bg(rgb(theme::status::running()))
                    .with_animation(
                        "running-pulse",
                        gpui::Animation::new(std::time::Duration::from_millis(1200))
                            .repeat()
                            .with_easing(gpui::pulsating_between(0.35, 1.0)),
                        |dot, t| dot.opacity(t),
                    ),
            )
            .into_any_element(),
        TabStatus::Error { .. } | TabStatus::Failed => frame()
            .child(icon_el(icon::ERROR, theme::status::error(), 14.))
            .into_any_element(),
        TabStatus::NeedsYou => frame()
            .child(icon_el(icon::NEEDS_YOU, theme::status::bell(), 14.))
            .into_any_element(),
        TabStatus::Bell => frame()
            .child(icon_el(icon::BELL, theme::status::bell(), 14.))
            .into_any_element(),
        TabStatus::Done => frame()
            .child(icon_el(icon::CHECK, theme::status::idle(), 14.))
            .into_any_element(),
        TabStatus::Idle => frame()
            .child(icon_el(icon::PROMPT, theme::status::idle(), 14.))
            .into_any_element(),
    }
}

/// Small outlined label on rows whose tab has Claude Code in front.
pub(crate) fn claude_badge() -> impl IntoElement {
    div()
        .debug_selector(|| "claude-badge".to_owned())
        .flex_none()
        .px(px(4.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(theme::border::control()))
        .text_size(px(theme::size::UI_FONT_SMALL))
        .text_color(rgb(theme::text::muted()))
        .child("Claude")
}

pub(crate) fn icon_el(path: &'static str, colour: u32, size: f32) -> impl IntoElement {
    svg()
        .path(path)
        .size(px(size))
        .flex_none()
        .text_color(rgb(colour))
}

fn footer(cx: &mut Context<Workspace>) -> impl IntoElement {
    let button = |id: &'static str, icon_path: &'static str, label: &'static str| {
        div()
            .id(id)
            .flex_1()
            .h(px(32.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(theme::radius::SEARCH))
            .text_color(rgb(theme::text::secondary()))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::selection::shown_tab())))
            .child(icon_el(icon_path, theme::text::secondary(), 14.))
            .child(label)
    };
    div()
        .flex_none()
        .flex()
        .gap(px(4.))
        .p(px(8.))
        .border_t_1()
        .border_color(rgb(theme::border::divider()))
        .child(
            button("footer-new-tab", icon::PLUS, "New tab")
                .on_click(cx.listener(|_, _, window, cx| window.dispatch_action(Box::new(NewTab), cx))),
        )
        .child(
            button("footer-new-group", icon::FOLDER_PLUS, "New group")
                .on_click(cx.listener(|_, _, window, cx| window.dispatch_action(Box::new(NewGroup), cx))),
        )
}

/// Rows the keyboard cursor visits, top to bottom (tabs of collapsed groups are skipped).
pub(crate) fn visible_items(workspace: &Workspace) -> Vec<SidebarItem> {
    let session = &workspace.session;
    let mut items = Vec::new();
    for group in &session.groups {
        items.push(SidebarItem::Group(group.id));
        if !group.collapsed {
            items.extend(session.group_tabs(group.id).map(|t| SidebarItem::Tab(t.id)));
        }
    }
    items.extend(
        session
            .tabs
            .iter()
            .filter(|t| t.group.is_none())
            .map(|t| SidebarItem::Tab(t.id)),
    );
    items
}

fn move_cursor(workspace: &mut Workspace, delta: isize, cx: &mut Context<Workspace>) {
    let items = visible_items(workspace);
    let current = workspace
        .sidebar_cursor
        .unwrap_or(SidebarItem::Tab(workspace.session.layout.focused));
    let index = items.iter().position(|i| *i == current).unwrap_or(0) as isize;
    let next = (index + delta).clamp(0, items.len() as isize - 1) as usize;
    workspace.sidebar_cursor = Some(items[next]);
    cx.notify();
}

fn confirm(workspace: &mut Workspace, _: &SidebarConfirm, window: &mut Window, cx: &mut Context<Workspace>) {
    match workspace.sidebar_cursor {
        Some(SidebarItem::Tab(tab)) => workspace.activate_tab(tab, window, cx),
        Some(SidebarItem::Group(group)) => workspace.toggle_group(group, window, cx),
        None => {}
    }
}

fn cancel(workspace: &mut Workspace, _: &SidebarCancel, window: &mut Window, cx: &mut Context<Workspace>) {
    workspace.sidebar_cursor = None;
    workspace.focus_terminal(window, cx);
    cx.notify();
}

/// →: expand a collapsed group, or step into its first tab.
fn expand(workspace: &mut Workspace, _: &SidebarExpand, window: &mut Window, cx: &mut Context<Workspace>) {
    if let Some(SidebarItem::Group(group)) = workspace.sidebar_cursor {
        let collapsed = workspace.session.group(group).is_some_and(|g| g.collapsed);
        if collapsed {
            workspace.set_group_collapsed(group, false, window, cx);
        } else {
            move_cursor(workspace, 1, cx);
        }
    }
}

/// ←: collapse the group under the cursor (or the group of the tab under it).
fn collapse(
    workspace: &mut Workspace,
    _: &SidebarCollapse,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let group = match workspace.sidebar_cursor {
        Some(SidebarItem::Group(g)) => Some(g),
        Some(SidebarItem::Tab(t)) => workspace.session.tab(t).and_then(|t| t.group),
        None => None,
    };
    if let Some(group) = group {
        workspace.set_group_collapsed(group, true, window, cx);
        workspace.sidebar_cursor = Some(SidebarItem::Group(group));
        cx.notify();
    }
}
