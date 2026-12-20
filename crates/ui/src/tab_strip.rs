//! The horizontal tab strip (Settings › Tabs & groups › Tab position › Horizontal): the
//! same tabs, groups and order as the sidebar, drawn as a Chrome-style row below the
//! title bar. For each group a coloured chip (click: collapse/expand; right-click: group
//! menu; collapsed: red tab count and an attention mark), then its tabs underlined in the
//! group colour; a divider; the ungrouped tabs; then New tab and Search.
//!
//! Tabs share the width between 200 and 76 px; past that the strip scrolls (arrows, wheel)
//! and keeps the focused tab in view.

use gpui::{
    AnyElement, Context, DragMoveEvent, FontWeight, IntoElement, MouseButton, ParentElement, ScrollHandle,
    SharedString, Styled, Window, div, point, prelude::*, px, rgb,
};
use model::{Group, Tab, TabDrop};

use crate::assets::icon;
use crate::palette::PaletteMode;
use crate::sidebar::{DraggedGroup, DraggedTab, icon_el};
use crate::status_bar::group_hex;
use crate::workspace::{DropHint, Workspace, display_title};

pub const STRIP_HEIGHT: f32 = 36.0;
pub const MAX_TAB: f32 = 200.0;
pub const MIN_TAB: f32 = 76.0;
/// New tab + Search on the right, plus padding.
const CONTROLS: f32 = 84.0;
/// Width of the scroll arrows shown when the strip overflows.
const ARROWS: f32 = 48.0;

/// Width of each tab for `tabs` tabs in `available` pixels, and whether the strip scrolls.
pub fn tab_width(available: f32, tabs: usize) -> (f32, bool) {
    if tabs == 0 {
        return (MAX_TAB, false);
    }
    let fair = available / tabs as f32;
    if fair < MIN_TAB {
        (MIN_TAB, true)
    } else {
        (fair.min(MAX_TAB), false)
    }
}

/// Rough width of a group chip (name + count), so tabs can be sized before layout.
fn chip_width(group: &Group, collapsed_count: bool) -> f32 {
    let name = if group.name.is_empty() {
        5
    } else {
        group.name.chars().count()
    };
    28.0 + name as f32 * 7.0 + if collapsed_count { 26.0 } else { 0.0 }
}

pub(crate) fn render(ws: &Workspace, window: &mut Window, cx: &mut Context<Workspace>) -> AnyElement {
    let s = &ws.session;
    let viewport = f32::from(window.viewport_size().width);
    let visible_tabs: Vec<&Tab> = s
        .tabs
        .iter()
        .filter(|t| t.group.and_then(|g| s.group(g)).is_none_or(|g| !g.collapsed))
        .collect();
    let chips: f32 = s
        .groups
        .iter()
        .map(|g| chip_width(g, g.collapsed) + 6.0)
        .sum::<f32>()
        + if s.groups.is_empty() { 0.0 } else { 12.0 };
    let (width, _scrolls) = tab_width(viewport - CONTROLS - chips, visible_tabs.len());
    let show_status = crate::settings::status_icons(cx);
    let multi = s.layout.shown.len() > 1;

    let mut items: Vec<AnyElement> = Vec::new();
    let mut focused_index = None;
    for g in &s.groups {
        items.push(chip(ws, g, window, cx));
        if !g.collapsed {
            for t in s.group_tabs(g.id) {
                if t.id == s.layout.focused {
                    focused_index = Some(items.len());
                }
                items.push(tab(
                    ws,
                    t,
                    Some(group_hex(g.color)),
                    width,
                    show_status,
                    multi,
                    cx,
                ));
            }
        }
    }
    let ungrouped: Vec<&Tab> = s.tabs.iter().filter(|t| t.group.is_none()).collect();
    if !s.groups.is_empty() && !ungrouped.is_empty() {
        items.push(divider().into_any_element());
    }
    for t in ungrouped {
        if t.id == s.layout.focused {
            focused_index = Some(items.len());
        }
        items.push(tab(ws, t, None, width, show_status, multi, cx));
    }
    items.push(
        div()
            .id("strip-end")
            .w(px(24.))
            .h_full()
            .flex_none()
            .on_drop(
                cx.listener(|ws, d: &DraggedTab, window, cx| {
                    ws.drop_tab(d, TabDrop::UngroupedEnd, window, cx)
                }),
            )
            .into_any_element(),
    );

    // Keep the focused tab in view when it changes.
    let handle = ws.strip_scroll.clone();
    if focused_index != ws.strip_focused_index.get() {
        ws.strip_focused_index.set(focused_index);
        if let Some(ix) = focused_index {
            reveal(&handle, ix);
        }
    }
    let max = f32::from(handle.max_offset().x);
    let offset = -f32::from(handle.offset().x);
    let can_left = offset > 0.5;
    let can_right = offset < max - 0.5;
    let scrolls = max > 0.5;

    let arrow = |id: &'static str, label: &'static str, enabled: bool, delta: f32| {
        let handle = ws.strip_scroll.clone();
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .w(px(ARROWS / 2.))
            .h_full()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .text_color(rgb(if enabled {
                theme::text::secondary()
            } else {
                theme::text::faint()
            }))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::selection::shown_tab())))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        scroll_by(&handle, delta);
                        cx.notify();
                    }))
            })
            .child(label)
    };

    div()
        .id("tab-strip")
        .debug_selector(|| "tab-strip".to_owned())
        .h(px(STRIP_HEIGHT))
        .w_full()
        .flex_none()
        .flex()
        .items_end()
        .bg(rgb(theme::bg::chrome()))
        .border_b_1()
        .border_color(rgb(theme::border::divider()))
        .when(scrolls, |d| d.child(arrow("strip-left", "‹", can_left, 240.0)))
        .child(
            div()
                .id("strip-tabs")
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_end()
                .gap(px(2.))
                .px(px(6.))
                .overflow_x_scroll()
                .track_scroll(&ws.strip_scroll)
                .on_scroll(cx.listener(|ws, e: &gpui::ScrollEvent, window, cx| {
                    // A mouse wheel scrolls vertically; turn that into sideways scrolling.
                    let delta = e.delta.pixel_delta(window.line_height());
                    if f32::from(delta.x).abs() < f32::from(delta.y).abs() {
                        scroll_by(&ws.strip_scroll, f32::from(delta.y));
                    }
                    ws.dismiss_hover(cx);
                    cx.notify();
                }))
                .children(items),
        )
        .when(scrolls, |d| d.child(arrow("strip-right", "›", can_right, -240.0)))
        .child(
            div()
                .h_full()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(2.))
                .px(px(6.))
                .child(
                    control("strip-new-tab", icon::PLUS, "New tab (⌘T)")
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::NewTab), cx)),
                )
                .child(
                    control("strip-search", icon::SEARCH, "Search tabs (⌘K)").on_click(
                        cx.listener(|ws, _, window, cx| ws.open_palette(PaletteMode::Main, window, cx)),
                    ),
                ),
        )
        .into_any_element()
}

fn scroll_by(handle: &ScrollHandle, delta: f32) {
    let max = f32::from(handle.max_offset().x);
    let x = (f32::from(handle.offset().x) + delta).clamp(-max, 0.0);
    handle.set_offset(point(px(x), handle.offset().y));
}

/// Scrolls so item `ix` of the strip is fully visible.
fn reveal(handle: &ScrollHandle, ix: usize) {
    let (Some(item), view) = (handle.bounds_for_item(ix), handle.bounds()) else {
        return;
    };
    let offset = f32::from(handle.offset().x);
    let (left, right) = (f32::from(item.left()), f32::from(item.right()));
    let (view_left, view_right) = (f32::from(view.left()), f32::from(view.right()));
    let max = f32::from(handle.max_offset().x);
    let x = if left < view_left {
        offset + (view_left - left) + 8.0
    } else if right > view_right {
        offset - (right - view_right) - 8.0
    } else {
        return;
    };
    handle.set_offset(point(px(x.clamp(-max, 0.0)), handle.offset().y));
}

fn divider() -> impl IntoElement {
    div()
        .w(px(1.))
        .h(px(18.))
        .mb(px(9.))
        .mx(px(4.))
        .flex_none()
        .bg(rgb(theme::border::control()))
}

fn control(id: &'static str, path: &'static str, tip: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(theme::radius::BUTTON))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::selection::shown_tab())))
        .tooltip(move |window, cx| crate::tooltip::Tooltip::text(tip, window, cx))
        .child(icon_el(path, theme::text::secondary(), 15.))
}

fn chip(ws: &Workspace, g: &Group, window: &mut Window, cx: &mut Context<Workspace>) -> AnyElement {
    let id = g.id;
    let colour = group_hex(g.color);
    let signals = crate::settings::group_signals(&ws.session, id, cx);
    let name: SharedString = if g.name.is_empty() {
        "Group".into()
    } else {
        g.name.clone().into()
    };
    let menu_open = ws.group_menu.as_ref().is_some_and(|m| m.group == id);
    let dragged = DraggedGroup {
        group: id,
        name: name.clone(),
        color: colour,
    };
    let hint = match ws.drop_hint {
        Some(DropHint::Group { before: Some(b) }) if b == id => true,
        Some(DropHint::Tab(TabDrop::IntoGroup(g))) if g == id => true,
        _ => false,
    };
    div()
        .relative()
        .flex_none()
        .h_full()
        .flex()
        .items_center()
        .child(
            div()
                .id(("strip-group", id.0))
                .debug_selector(move || format!("strip-group-{}", id.0))
                .h(px(24.))
                .mb(px(4.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(theme::radius::TAB))
                .bg(rgb(colour))
                .text_color(rgb(theme::GroupColorToken::CHIP_TEXT))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(theme::size::UI_FONT_SMALL + 1.))
                .border_2()
                .border_color(rgb(if hint { theme::accent() } else { colour }))
                .cursor_pointer()
                .aria_label(name.clone())
                .on_click(cx.listener(move |ws, _, window, cx| ws.toggle_group(id, window, cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |ws, _, window, cx| ws.open_group_menu(id, window, cx)),
                )
                .on_drag(dragged, |d: &DraggedGroup, _, _, cx| cx.new(|_| d.clone()))
                .on_drag_move::<DraggedGroup>(cx.listener(
                    move |ws, e: &DragMoveEvent<DraggedGroup>, _, cx| {
                        if e.bounds.contains(&e.event.position) {
                            let left = e.event.position.x < e.bounds.center().x;
                            let before = if left { Some(id) } else { ws.group_after(id) };
                            ws.set_drop_hint(Some(DropHint::Group { before }), cx);
                        }
                    },
                ))
                .on_drag_move::<DraggedTab>(cx.listener(move |ws, e: &DragMoveEvent<DraggedTab>, _, cx| {
                    if e.bounds.contains(&e.event.position) {
                        ws.set_drop_hint(Some(DropHint::Tab(TabDrop::IntoGroup(id))), cx);
                    }
                }))
                .on_drop(cx.listener(move |ws, d: &DraggedTab, window, cx| {
                    ws.drop_tab(d, TabDrop::IntoGroup(id), window, cx)
                }))
                .on_drop(
                    cx.listener(move |ws, d: &DraggedGroup, window, cx| {
                        ws.drop_group(d, Some(id), window, cx)
                    }),
                )
                .child(name)
                .when(g.collapsed, |chip| {
                    chip.child(
                        crate::count_badge::count_badge(format!("strip-group-count-{}", id.0), signals.tabs)
                            .debug_selector(move || format!("strip-group-count-{}", id.0)),
                    )
                    .when(signals.needs_you || signals.error || signals.bell, |chip| {
                        chip.child(icon_el(
                            if signals.needs_you {
                                icon::NEEDS_YOU
                            } else if signals.error {
                                icon::ERROR
                            } else {
                                icon::BELL
                            },
                            theme::GroupColorToken::CHIP_TEXT,
                            12.,
                        ))
                    })
                }),
        )
        .when(menu_open, |d| {
            d.child(crate::group_menu::render_below(ws, id, window, cx))
        })
        .into_any_element()
}

fn tab(
    ws: &Workspace,
    t: &Tab,
    underline: Option<u32>,
    width: f32,
    show_status: bool,
    multi: bool,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let id = t.id;
    let s = &ws.session;
    let focused = s.layout.focused == id;
    let slot = s.layout.shown.iter().position(|x| *x == id).filter(|_| multi);
    let title = display_title(t);
    let dragged = DraggedTab {
        tab: id,
        title: title.clone().into(),
        group: t.group,
    };
    let hint = match ws.drop_hint {
        Some(DropHint::Tab(TabDrop::Before(x))) if x == id => Some(true),
        Some(DropHint::Tab(TabDrop::After(x))) if x == id => Some(false),
        _ => None,
    };
    let row_group: SharedString = format!("strip-tab-{}", id.0).into();
    let terminal_bg = theme::terminal::background();
    div()
        .id(("strip-tab", id.0))
        .debug_selector(move || format!("strip-tab-{}", id.0))
        .group(row_group.clone())
        .relative()
        .w(px(width))
        .flex_none()
        .h(px(STRIP_HEIGHT - 4.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded_t(px(theme::radius::TAB))
        .when(focused, |d| d.bg(rgb(terminal_bg)))
        .when(!focused, |d| {
            d.hover(|st| st.bg(rgb(theme::selection::shown_tab())))
        })
        .cursor_pointer()
        .aria_label(SharedString::from(title.clone()))
        .aria_description(SharedString::from(crate::hover_card::describe(ws, id, cx)))
        .on_hover(cx.listener(move |ws, hovered: &bool, window, cx| {
            let x = f32::from(window.mouse_position().x) - 40.0;
            let bottom = theme::size::TITLE_BAR + STRIP_HEIGHT;
            ws.hover_tab(id, *hovered, crate::hover_card::Anchor::Below { x, bottom }, cx);
        }))
        .on_click(cx.listener(move |ws, e: &gpui::ClickEvent, window, cx| {
            if e.modifiers().platform {
                ws.show_tab_beside(id, window, cx);
            } else {
                ws.activate_tab(id, window, cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |ws, e: &gpui::MouseDownEvent, _, cx| ws.open_tab_menu(id, e.position, cx)),
        )
        .on_drag(dragged, |d: &DraggedTab, _, _, cx| cx.new(|_| d.clone()))
        .on_drag_move::<DraggedTab>(cx.listener(move |ws, e: &DragMoveEvent<DraggedTab>, _, cx| {
            if e.bounds.contains(&e.event.position) {
                let left = e.event.position.x < e.bounds.center().x;
                let target = if left {
                    TabDrop::Before(id)
                } else {
                    TabDrop::After(id)
                };
                ws.set_drop_hint(Some(DropHint::Tab(target)), cx);
            }
        }))
        .on_drop(
            cx.listener(move |ws, d: &DraggedTab, window, cx| {
                ws.drop_tab(d, TabDrop::Before(id), window, cx)
            }),
        )
        .when(show_status, |d| d.child(crate::sidebar::status_icon(t.status)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(theme::size::UI_FONT_SMALL + 1.))
                .text_color(rgb(if focused {
                    theme::text::primary()
                } else {
                    theme::text::secondary()
                }))
                .child(title),
        )
        .when_some(slot, |d, slot| {
            d.child(
                div()
                    .flex_none()
                    .px(px(4.))
                    .rounded(px(3.))
                    .bg(rgb(theme::bg::input()))
                    .text_size(px(10.))
                    .text_color(rgb(theme::text::muted()))
                    .child((slot + 1).to_string()),
            )
        })
        .child(
            div()
                .id(("strip-close", id.0))
                .debug_selector(move || format!("strip-close-{}", id.0))
                .flex_none()
                .size(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .text_color(rgb(theme::text::faint()))
                .when(!focused, |d| {
                    d.invisible().group_hover(row_group.clone(), |st| st.visible())
                })
                .hover(|st| {
                    st.bg(rgb(theme::selection::focused_tab()))
                        .text_color(rgb(theme::text::primary()))
                })
                .on_click(cx.listener(move |ws, _, window, cx| {
                    cx.stop_propagation();
                    ws.request_close_tab(id, window, cx);
                }))
                .child("✕"),
        )
        .when_some(underline, |d, colour| {
            d.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left(px(6.))
                    .right(px(6.))
                    .h(px(2.))
                    .bg(rgb(colour)),
            )
        })
        .when_some(hint, |d, left| {
            let bar = div()
                .absolute()
                .top(px(4.))
                .bottom(px(4.))
                .w(px(2.))
                .bg(rgb(theme::accent()));
            d.child(if left { bar.left_0() } else { bar.right_0() })
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_shrink_then_scroll() {
        assert_eq!(
            tab_width(1000.0, 3),
            (MAX_TAB, false),
            "few tabs keep their full width"
        );
        assert_eq!(tab_width(1000.0, 8), (125.0, false), "more tabs share the space");
        let (w, scrolls) = tab_width(1000.0, 13);
        assert!(
            !scrolls && (w - 1000.0 / 13.0).abs() < 0.01,
            "just above the minimum"
        );
        assert_eq!(
            tab_width(1000.0, 20),
            (MIN_TAB, true),
            "past the minimum the strip scrolls"
        );
        assert_eq!(tab_width(500.0, 0), (MAX_TAB, false));
    }
}
