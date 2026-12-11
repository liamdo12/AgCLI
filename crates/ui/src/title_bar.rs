//! The 40px title bar drawn beside the native traffic lights: sidebar toggle,
//! focused tab title, the "show beside" button with the n/4 count, and settings.

use gpui::{
    App, IntoElement, ParentElement, SharedString, Styled, Window, WindowControlArea, div, prelude::*, px,
    rgb,
};
use model::MAX_SHOWN;

use crate::assets::icon;
use crate::sidebar::icon_el;
use crate::tooltip::Tooltip;
use crate::{OpenSettings, ShowBeside, ToggleSidebar};

pub struct TitleBarState {
    pub title: SharedString,
    pub running: bool,
    pub shown: usize,
    pub can_show_beside: bool,
}

fn button(id: &'static str, enabled: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(26.))
        .min_w(px(26.))
        .px(px(6.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .rounded(px(theme::radius::BUTTON))
        .text_size(px(theme::size::UI_FONT_SMALL))
        .text_color(rgb(if enabled {
            theme::text::SECONDARY
        } else {
            theme::text::FAINT
        }))
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(|s| s.bg(rgb(theme::selection::FOCUSED_TAB)))
        })
}

pub fn title_bar(state: TitleBarState) -> impl IntoElement {
    let dot = div()
        .size(px(8.))
        .rounded_full()
        .flex_none()
        .bg(rgb(if state.running {
            theme::status::RUNNING
        } else {
            theme::status::IDLE
        }));
    let enabled = state.can_show_beside;
    div()
        .id("title-bar")
        .h(px(theme::size::TITLE_BAR))
        .flex_none()
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .pl(px(theme::size::TRAFFIC_LIGHTS_WIDTH))
        .pr(px(10.))
        .bg(rgb(theme::bg::CHROME))
        .border_b_1()
        .border_color(rgb(theme::border::DIVIDER))
        .window_control_area(WindowControlArea::Drag)
        .on_click(|event, window, _| {
            if event.click_count() == 2 {
                window.titlebar_double_click();
            }
        })
        .child(
            button("toggle-sidebar", true)
                .tooltip(|window: &mut Window, cx: &mut App| Tooltip::text("Toggle sidebar (⌘B)", window, cx))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx))
                .child(icon_el(icon::SIDEBAR, theme::text::SECONDARY, 15.)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(dot)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(theme::size::UI_FONT))
                        .text_color(rgb(theme::text::PRIMARY))
                        .child(state.title),
                ),
        )
        .child(
            button("show-beside", enabled)
                .tooltip(|window: &mut Window, cx: &mut App| {
                    Tooltip::text("Show a tab beside (⌘D)", window, cx)
                })
                .when(enabled, |b| {
                    b.on_click(|_, window, cx| window.dispatch_action(Box::new(ShowBeside), cx))
                })
                .child(icon_el(
                    icon::SPLIT,
                    if enabled {
                        theme::text::SECONDARY
                    } else {
                        theme::text::FAINT
                    },
                    15.,
                ))
                .child(format!("{}/{MAX_SHOWN}", state.shown)),
        )
        .child(
            button("settings", true)
                .tooltip(|window: &mut Window, cx: &mut App| Tooltip::text("Settings (⌘,)", window, cx))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx))
                .child(icon_el(icon::GEAR, theme::text::SECONDARY, 15.)),
        )
}
