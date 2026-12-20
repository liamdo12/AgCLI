//! The collapsed sidebar (60px rail): search, one tile per group, status dots for the
//! focused tab's group, `>_` tiles for ungrouped tabs, and `+` at the bottom.

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px,
    rgb,
};
use model::{TabId, TabStatus};

use crate::NewTab;
use crate::assets::icon;
use crate::palette::PaletteMode;
use crate::sidebar::icon_el;
use crate::status_bar::group_hex;
use crate::tooltip::Tooltip;
use crate::workspace::{Workspace, display_title};

/// Mixes a colour with the sidebar background (`amount` of the colour).
fn tint(hex: u32, amount: f32) -> u32 {
    let bg = theme::bg::sidebar();
    let mix = |shift: u32| {
        let c = ((hex >> shift) & 0xFF) as f32;
        let b = ((bg >> shift) & 0xFF) as f32;
        ((c * amount + b * (1.0 - amount)).round() as u32) << shift
    };
    mix(16) | mix(8) | mix(0)
}

fn status_colour(status: TabStatus) -> u32 {
    match status {
        TabStatus::Running => theme::status::running(),
        TabStatus::Error { .. } | TabStatus::Failed => theme::status::error(),
        TabStatus::Bell | TabStatus::NeedsYou => theme::status::bell(),
        TabStatus::Idle | TabStatus::Done => theme::status::idle(),
    }
}

fn tile(id: impl Into<gpui::ElementId>) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .size(px(40.))
        .flex_none()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(theme::radius::RAIL_TILE))
        .cursor_pointer()
}

pub(crate) fn render(ws: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let s = &ws.session;
    let focused_group = s.focused_tab().group;
    let mut items: Vec<AnyElement> = Vec::new();

    for g in &s.groups {
        let id = g.id;
        let colour = group_hex(g.color);
        let signals = crate::settings::group_signals(s, id, cx);
        let errors = s
            .group_tabs(id)
            .filter(|t| matches!(t.status, TabStatus::Error { .. } | TabStatus::Failed))
            .count();
        let tip = format!(
            "{} · {} tab{} · {} error{}",
            g.name,
            signals.tabs,
            if signals.tabs == 1 { "" } else { "s" },
            errors,
            if errors == 1 { "" } else { "s" }
        );
        let letter: SharedString = g
            .name
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or("G".into())
            .into();
        items.push(
            tile(("rail-group", id.0))
                .bg(rgb(tint(colour, 0.16)))
                .border(px(1.5))
                .border_color(rgb(colour))
                .text_color(rgb(colour))
                .font_weight(FontWeight::SEMIBOLD)
                .tooltip(move |window, cx| Tooltip::text(tip.clone(), window, cx))
                .on_click(cx.listener(move |ws, _, window, cx| {
                    let first = ws.session.group_tabs(id).next().map(|t| t.id);
                    if let Some(first) = first {
                        ws.activate_tab(first, window, cx);
                    }
                }))
                .child(letter)
                .child(
                    // The tab count as the red pill; "needs you", an error or a bell shows as a dot.
                    crate::count_badge::count_badge(format!("rail-group-count-{}", id.0), signals.tabs)
                        .debug_selector(move || format!("rail-group-count-{}", id.0))
                        .absolute()
                        .bottom(px(-4.))
                        .right(px(-4.))
                        .border_1()
                        .border_color(rgb(theme::bg::sidebar())),
                )
                .when(signals.needs_you || signals.error || signals.bell, |tile| {
                    tile.child(
                        div()
                            .absolute()
                            .top(px(-3.))
                            .right(px(-3.))
                            .size(px(9.))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(theme::bg::sidebar()))
                            .bg(rgb(if signals.error && !signals.needs_you {
                                theme::status::error()
                            } else {
                                theme::status::bell()
                            })),
                    )
                })
                .into_any_element(),
        );
        if focused_group == Some(id) {
            let dots = s.group_tabs(id).map(|t| {
                let tab: TabId = t.id;
                let title = display_title(t);
                let focused = s.layout.focused == tab;
                div()
                    .id(("rail-dot", tab.0))
                    .size(px(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .when(focused, |d| d.border_1().border_color(rgb(colour)))
                    .tooltip(move |window, cx| Tooltip::text(title.clone(), window, cx))
                    .on_click(cx.listener(move |ws, _, window, cx| ws.activate_tab(tab, window, cx)))
                    .child(div().size(px(7.)).rounded_full().bg(rgb(status_colour(t.status))))
            });
            items.push(
                div()
                    .w(px(40.))
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(2.))
                    .children(dots)
                    .into_any_element(),
            );
        }
    }

    let hover_cards = cx.global::<crate::settings::Settings>().tabs.hover_preview;
    for t in s.tabs.iter().filter(|t| t.group.is_none()) {
        let tab = t.id;
        let title = display_title(t);
        let focused = s.layout.focused == tab;
        items.push(
            tile(("rail-tab", tab.0))
                .bg(rgb(if focused {
                    theme::selection::focused_tab()
                } else {
                    theme::bg::input()
                }))
                .border_1()
                .border_color(rgb(if focused {
                    theme::GroupColorToken::Blue.hex()
                } else {
                    theme::border::control()
                }))
                .hover(|st| st.bg(rgb(theme::selection::focused_tab())))
                .aria_label(SharedString::from(title.clone()))
                .aria_description(SharedString::from(crate::hover_card::describe(ws, tab, cx)))
                .when(!hover_cards, |d| {
                    d.tooltip(move |window, cx| Tooltip::text(title.clone(), window, cx))
                })
                .on_hover(cx.listener(move |ws, hovered: &bool, window, cx| {
                    let anchor = crate::hover_card::beside(theme::size::RAIL, window);
                    ws.hover_tab(tab, *hovered, anchor, cx);
                }))
                .on_click(cx.listener(move |ws, _, window, cx| ws.activate_tab(tab, window, cx)))
                .child(icon_el(icon::PROMPT, status_colour(t.status), 16.))
                .into_any_element(),
        );
    }

    div()
        .id("rail")
        .w(px(theme::size::RAIL))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .py(px(10.))
        .gap(px(10.))
        .bg(rgb(theme::bg::sidebar()))
        .border_r_1()
        .border_color(rgb(theme::border::divider()))
        .child(
            tile("rail-search")
                .bg(rgb(theme::bg::input()))
                .border_1()
                .border_color(rgb(theme::border::control()))
                .hover(|st| st.border_color(rgb(theme::border::popover())))
                .tooltip(|window, cx| Tooltip::text("Search tabs (⌘K)", window, cx))
                .on_click(cx.listener(|ws, _, window, cx| ws.open_palette(PaletteMode::Main, window, cx)))
                .child(icon_el(icon::SEARCH, theme::text::muted(), 16.)),
        )
        .child(
            div()
                .id("rail-items")
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .pt(px(4.))
                .overflow_y_scroll()
                .children(items),
        )
        .child(
            tile("rail-new-tab")
                .hover(|st| st.bg(rgb(theme::selection::shown_tab())))
                .tooltip(|window, cx| Tooltip::text("New tab (⌘T)", window, cx))
                .on_click(cx.listener(|_, _, window, cx| window.dispatch_action(Box::new(NewTab), cx)))
                .child(icon_el(icon::PLUS, theme::text::secondary(), 16.)),
        )
}

#[cfg(test)]
mod tests {
    use super::tint;

    #[test]
    fn tint_mixes_towards_the_sidebar_background() {
        assert_eq!(tint(0xFFFFFF, 0.0), theme::bg::sidebar());
        assert_eq!(tint(0x5B9BFF, 1.0), 0x5B9BFF);
    }
}
