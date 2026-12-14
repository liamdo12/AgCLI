//! The red tab-count pill on collapsed groups (sidebar header, rail tile, tab strip
//! chip). Screen readers hear "4 tabs".

use gpui::{FontWeight, ParentElement, Role, SharedString, Styled, div, prelude::*, px, rgb};

pub fn count_badge(id: impl Into<SharedString>, tabs: usize) -> gpui::Stateful<gpui::Div> {
    let label = if tabs == 1 {
        "1 tab".to_owned()
    } else {
        format!("{tabs} tabs")
    };
    div()
        .id(id.into())
        .role(Role::Label)
        .aria_label(SharedString::from(label))
        .min_w(px(18.))
        .h(px(16.))
        .px(px(5.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb(theme::count_badge::BACKGROUND))
        .text_color(rgb(theme::count_badge::TEXT))
        .font_weight(FontWeight::BOLD)
        .text_size(px(10.))
        .child(tabs.to_string())
}
