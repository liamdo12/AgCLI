//! The 280px vertical tab sidebar: search button, tab rows (grouped, then
//! ungrouped), and the footer with "New tab" / "New group".

use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px, rgb, svg,
};
use model::{Tab, TabId, TabStatus};

use crate::assets::icon;
use crate::workspace::{Workspace, display_title};
use crate::{NewTab, SIDEBAR_KEY_CONTEXT, SidebarCancel, SidebarConfirm, SidebarNext, SidebarPrevious};

pub(crate) fn render(
    workspace: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let sidebar_focused = workspace.sidebar_focus.is_focused(window);
    let session = &workspace.session;
    let mut list: Vec<AnyElement> = Vec::new();
    let mut current_group = None;
    let mut ungrouped_label_shown = false;
    for tab in &session.tabs {
        if tab.group != current_group {
            current_group = tab.group;
            if let Some(group) = tab.group.and_then(|g| session.group(g)) {
                list.push(section_label(group.name.clone().into()).into_any_element());
            }
        }
        if tab.group.is_none() && !ungrouped_label_shown {
            ungrouped_label_shown = true;
            list.push(section_label("Ungrouped".into()).into_any_element());
        }
        let keyboard_cursor = sidebar_focused && workspace.sidebar_cursor == Some(tab.id);
        list.push(tab_row(workspace, tab, keyboard_cursor, cx).into_any_element());
    }

    div()
        .id("sidebar")
        .key_context(SIDEBAR_KEY_CONTEXT)
        .track_focus(&workspace.sidebar_focus)
        .on_action(cx.listener(move_cursor_up))
        .on_action(cx.listener(move_cursor_down))
        .on_action(cx.listener(confirm))
        .on_action(cx.listener(cancel))
        .w(px(theme::size::SIDEBAR))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .bg(rgb(theme::bg::SIDEBAR))
        .border_r_1()
        .border_color(rgb(theme::border::DIVIDER))
        .child(search_button())
        .child(
            div()
                .id("tab-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pb(px(8.))
                .children(list),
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
        .bg(rgb(theme::bg::INPUT))
        .border_1()
        .border_color(rgb(theme::border::CONTROL))
        .text_color(rgb(theme::text::MUTED))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(theme::border::POPOVER)))
        .child(icon_el(icon::SEARCH, theme::text::MUTED, 14.))
        .child(div().flex_1().child("Search tabs"))
        .child(
            div()
                .text_size(px(theme::size::UI_FONT_SMALL))
                .text_color(rgb(theme::text::FAINT))
                .child("⌘K"),
        )
}

fn section_label(text: SharedString) -> impl IntoElement {
    div()
        .px(px(16.))
        .pt(px(10.))
        .pb(px(4.))
        .text_size(px(theme::size::UI_FONT_SMALL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(theme::text::FAINT))
        .child(text)
}

fn tab_row(
    workspace: &Workspace,
    tab: &Tab,
    keyboard_cursor: bool,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let layout = &workspace.session.layout;
    let focused = layout.focused == tab.id;
    let shown = layout.shown.contains(&tab.id);
    let background = if focused {
        Some(theme::selection::FOCUSED_TAB)
    } else if shown {
        Some(theme::selection::SHOWN_TAB)
    } else {
        None
    };
    // Meta text on the focused row uses the muted colour for contrast (see theme).
    let meta = match tab.status {
        TabStatus::Error { code } => Some((format!("exit {code}"), theme::status::ERROR_TEXT)),
        _ => None,
    };
    let id = tab.id;
    div()
        .id(("tab", id.0))
        .mx(px(8.))
        .h(px(theme::size::TAB_ROW))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(theme::radius::TAB))
        .border_1()
        .border_color(if keyboard_cursor {
            rgb(theme::GroupColorToken::Blue.hex())
        } else {
            gpui::transparent_black().into()
        })
        .when_some(background, |row, bg| row.bg(rgb(bg)))
        .when(!focused, |row| {
            row.hover(|s| s.bg(rgb(theme::selection::SHOWN_TAB)))
        })
        .cursor_pointer()
        .on_click(cx.listener(move |workspace, _, window, cx| workspace.activate_tab(id, window, cx)))
        .child(status_icon(tab.status))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(rgb(if focused {
                    theme::text::PRIMARY
                } else {
                    theme::text::SECONDARY
                }))
                .child(display_title(tab)),
        )
        .when_some(meta, |row, (text, colour)| {
            row.child(
                div()
                    .flex_none()
                    .text_size(px(theme::size::UI_FONT_SMALL))
                    .text_color(rgb(colour))
                    .child(text),
            )
        })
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
        TabStatus::Running => frame()
            .child(div().size(px(8.)).rounded_full().bg(rgb(theme::status::RUNNING)))
            .into_any_element(),
        TabStatus::Error { .. } => frame()
            .child(icon_el(icon::ERROR, theme::status::ERROR, 14.))
            .into_any_element(),
        TabStatus::Bell => frame()
            .child(icon_el(icon::BELL, theme::status::BELL, 14.))
            .into_any_element(),
        TabStatus::Done => frame()
            .child(icon_el(icon::CHECK, theme::status::IDLE, 14.))
            .into_any_element(),
        TabStatus::Idle => frame()
            .child(icon_el(icon::PROMPT, theme::status::IDLE, 14.))
            .into_any_element(),
    }
}

pub(crate) fn icon_el(path: &'static str, colour: u32, size: f32) -> impl IntoElement {
    svg()
        .path(path)
        .size(px(size))
        .flex_none()
        .text_color(rgb(colour))
}

fn footer(cx: &mut Context<Workspace>) -> impl IntoElement {
    let button = |id: &'static str, icon_path: &'static str, label: &'static str, enabled: bool| {
        div()
            .id(id)
            .flex_1()
            .h(px(32.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(theme::radius::SEARCH))
            .text_color(rgb(if enabled {
                theme::text::SECONDARY
            } else {
                theme::text::FAINT
            }))
            .when(enabled, |b| {
                b.cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::selection::SHOWN_TAB)))
            })
            .child(icon_el(
                icon_path,
                if enabled {
                    theme::text::SECONDARY
                } else {
                    theme::text::FAINT
                },
                14.,
            ))
            .child(label)
    };
    div()
        .flex_none()
        .flex()
        .gap(px(4.))
        .p(px(8.))
        .border_t_1()
        .border_color(rgb(theme::border::DIVIDER))
        .child(
            button("footer-new-tab", icon::PLUS, "New tab", true)
                .on_click(cx.listener(|_, _, window, cx| window.dispatch_action(Box::new(NewTab), cx))),
        )
        .child(button("footer-new-group", icon::FOLDER_PLUS, "New group", false))
}

fn visible_tabs(workspace: &Workspace) -> Vec<TabId> {
    workspace.session.tabs.iter().map(|t| t.id).collect()
}

fn move_cursor(workspace: &mut Workspace, delta: isize, cx: &mut Context<Workspace>) {
    let tabs = visible_tabs(workspace);
    let current = workspace
        .sidebar_cursor
        .unwrap_or(workspace.session.layout.focused);
    let index = tabs.iter().position(|t| *t == current).unwrap_or(0) as isize;
    let next = (index + delta).clamp(0, tabs.len() as isize - 1) as usize;
    workspace.sidebar_cursor = Some(tabs[next]);
    cx.notify();
}

fn move_cursor_up(
    workspace: &mut Workspace,
    _: &SidebarPrevious,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) {
    move_cursor(workspace, -1, cx);
}

fn move_cursor_down(workspace: &mut Workspace, _: &SidebarNext, _: &mut Window, cx: &mut Context<Workspace>) {
    move_cursor(workspace, 1, cx);
}

fn confirm(workspace: &mut Workspace, _: &SidebarConfirm, window: &mut Window, cx: &mut Context<Workspace>) {
    if let Some(tab) = workspace.sidebar_cursor {
        workspace.activate_tab(tab, window, cx);
    }
}

fn cancel(workspace: &mut Workspace, _: &SidebarCancel, window: &mut Window, cx: &mut Context<Workspace>) {
    workspace.sidebar_cursor = None;
    workspace.focus_terminal(window, cx);
    cx.notify();
}
