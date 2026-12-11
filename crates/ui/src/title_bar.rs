//! The 40px title bar drawn beside the native traffic lights.

use gpui::{IntoElement, ParentElement, SharedString, Styled, WindowControlArea, div, prelude::*, px, rgb};

/// Title bar content: a drag area showing the focused tab's title.
pub fn title_bar(title: SharedString, running: bool) -> impl IntoElement {
    let dot = div().size(px(8.)).rounded_full().flex_none().bg(rgb(if running {
        theme::status::RUNNING
    } else {
        theme::status::IDLE
    }));
    div()
        .id("title-bar")
        .h(px(theme::size::TITLE_BAR))
        .flex_none()
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .pl(px(theme::size::TRAFFIC_LIGHTS_WIDTH))
        .pr(px(theme::size::TRAFFIC_LIGHTS_WIDTH))
        .bg(rgb(theme::bg::CHROME))
        .border_b_1()
        .border_color(rgb(theme::border::DIVIDER))
        .window_control_area(WindowControlArea::Drag)
        .on_click(|event, window, _| {
            if event.click_count() == 2 {
                window.titlebar_double_click();
            }
        })
        .child(dot)
        .child(
            div()
                .text_size(px(theme::size::UI_FONT))
                .text_color(rgb(theme::text::PRIMARY))
                .truncate()
                .child(title),
        )
}
