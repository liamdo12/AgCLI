//! The group menu (⋯ on a group header, or right-click): rename, colour, folder for
//! new tabs, and group actions. Anchored to the right of the header.

use gpui::{
    Anchor, Context, Entity, FontWeight, IntoElement, ParentElement, SharedString, Styled, Subscription,
    Window, anchored, deferred, div, point, prelude::*, px, rgb,
};
use model::{GroupColor, GroupId};

use crate::assets::icon;
use crate::sidebar::icon_el;
use crate::status_bar::group_hex;
use crate::text_field::TextField;
use crate::workspace::{Workspace, display_path};

/// State of the open group menu.
pub(crate) struct GroupMenu {
    pub group: GroupId,
    pub name: Entity<TextField>,
    pub _events: Subscription,
}

pub(crate) fn render(
    workspace: &Workspace,
    group: GroupId,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    render_at(workspace, group, false, window, cx)
}

/// The same menu, opened below a group chip in the horizontal tab strip.
pub(crate) fn render_below(
    workspace: &Workspace,
    group: GroupId,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    render_at(workspace, group, true, window, cx)
}

fn render_at(
    workspace: &Workspace,
    group: GroupId,
    below: bool,
    _window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let Some(menu) = workspace.group_menu.as_ref() else {
        return div();
    };
    let Some(g) = workspace.session.group(group) else {
        return div();
    };
    let tab_count = workspace.session.group_tabs(group).count();
    let current = g.color;
    let collapsed = g.collapsed;

    let swatches = GroupColor::ALL.into_iter().map(|color| {
        let selected = color == current;
        div()
            .id(SharedString::from(format!("swatch-{color:?}")))
            .size(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_2()
            .border_color(if selected {
                rgb(theme::text::primary()).into()
            } else {
                gpui::transparent_black()
            })
            .cursor_pointer()
            .tooltip(move |window, cx| crate::tooltip::Tooltip::text(format!("{color:?}"), window, cx))
            .on_click(cx.listener(move |ws, _, window, cx| ws.recolor_group(group, color, window, cx)))
            .child(div().size(px(14.)).rounded_full().bg(rgb(group_hex(color))))
    });

    let item = |id: &'static str, label: String, hint: Option<&'static str>, colour: u32, enabled: bool| {
        div()
            .id(id)
            .h(px(28.))
            .px(px(8.))
            .flex()
            .items_center()
            .rounded(px(theme::radius::BUTTON))
            .text_color(rgb(if enabled { colour } else { theme::text::faint() }))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::selection::focused_tab())))
            })
            .child(div().flex_1().child(label))
            .when_some(hint, |d, hint| {
                d.child(div().text_color(rgb(theme::text::faint())).child(hint))
            })
    };
    let divider = || div().my(px(6.)).h(px(1.)).bg(rgb(theme::border::popover()));

    let panel = div()
        .id("group-menu")
        .occlude()
        .w(px(272.))
        .p(px(8.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .rounded(px(theme::radius::POPOVER))
        .bg(rgb(theme::bg::popover()))
        .border_1()
        .border_color(rgb(theme::border::popover()))
        .shadow_lg()
        .font_family(theme::font::UI)
        .text_size(px(theme::size::UI_FONT))
        .text_color(rgb(theme::text::primary()))
        .on_mouse_down_out(cx.listener(|ws, _, window, cx| ws.close_group_menu(window, cx)))
        .child(
            div()
                .px(px(8.))
                .py(px(6.))
                .rounded(px(theme::radius::BUTTON))
                .bg(rgb(theme::bg::input()))
                .border_1()
                .border_color(rgb(theme::border::control()))
                .child(menu.name.clone()),
        )
        .child(div().py(px(6.)).flex().justify_between().children(swatches))
        .child(divider())
        .child(
            div()
                .px(px(8.))
                .text_size(px(theme::size::UI_FONT_SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme::text::faint()))
                .child("New tabs open in"),
        )
        .child(
            div()
                .px(px(8.))
                .py(px(4.))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(icon_el(icon::FOLDER, theme::text::muted(), 14.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(theme::font::TERMINAL)
                        .text_size(px(theme::size::UI_FONT_SMALL))
                        .text_color(rgb(theme::text::secondary()))
                        .child(display_path(&g.cwd)),
                )
                .child(
                    div()
                        .id("group-cwd-change")
                        .px(px(8.))
                        .py(px(2.))
                        .rounded(px(theme::radius::BUTTON))
                        .border_1()
                        .border_color(rgb(theme::border::control()))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(theme::selection::focused_tab())))
                        .on_click(
                            cx.listener(move |ws, _, window, cx| ws.choose_group_folder(group, window, cx)),
                        )
                        .child("Change"),
                ),
        )
        .child(divider())
        .child(
            item(
                "group-new-tab",
                "New tab in group".into(),
                Some("⌘T"),
                theme::text::primary(),
                true,
            )
            .on_click(cx.listener(move |ws, _, window, cx| ws.new_tab_in_group(group, window, cx))),
        )
        .child(
            item(
                "group-collapse",
                if collapsed {
                    "Expand group"
                } else {
                    "Collapse group"
                }
                .into(),
                Some("⌘⇧["),
                theme::text::primary(),
                true,
            )
            .on_click(cx.listener(move |ws, _, window, cx| {
                ws.close_group_menu(window, cx);
                ws.toggle_group(group, window, cx);
            })),
        )
        .child({
            let enabled = workspace.session.can_extract_group(group);
            item(
                "group-move-window",
                "Move group to new window".into(),
                None,
                theme::text::primary(),
                enabled,
            )
            .when(enabled, |d| {
                d.on_click(cx.listener(move |ws, _, window, cx| ws.move_group_out(group, window, cx)))
            })
        })
        .child(
            item(
                "group-ungroup",
                "Ungroup tabs".into(),
                None,
                theme::text::primary(),
                true,
            )
            .on_click(cx.listener(move |ws, _, window, cx| ws.ungroup(group, window, cx))),
        )
        .child(divider())
        .child(
            item(
                "group-close",
                format!(
                    "Close group ({tab_count} tab{})",
                    if tab_count == 1 { "" } else { "s" }
                ),
                None,
                theme::status::error_text(),
                true,
            )
            .on_click(cx.listener(move |ws, _, window, cx| ws.close_group(group, window, cx))),
        );

    let holder = if below {
        div().absolute().bottom_0().left_0()
    } else {
        div().absolute().top_0().right_0()
    };
    let offset = if below {
        point(px(0.), px(4.))
    } else {
        point(px(8.), px(0.))
    };
    holder.child(
        deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .offset(offset)
                .snap_to_window_with_margin(px(8.))
                .child(panel),
        )
        .with_priority(1),
    )
}
