//! A small text tooltip for icon-only buttons.

use gpui::{
    AnyView, App, AppContext as _, IntoElement, ParentElement, Render, SharedString, Styled, Window, div, px,
    rgb,
};

pub struct Tooltip {
    text: SharedString,
}

impl Tooltip {
    pub fn text(text: impl Into<SharedString>, _window: &mut Window, cx: &mut App) -> AnyView {
        let text = text.into();
        cx.new(|_| Tooltip { text }).into()
    }
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(theme::radius::BUTTON))
            .bg(rgb(theme::bg::popover()))
            .border_1()
            .border_color(rgb(theme::border::popover()))
            .shadow_md()
            .font_family(theme::font::UI)
            .text_size(px(theme::size::UI_FONT_SMALL))
            .text_color(rgb(theme::text::primary()))
            .child(self.text.clone())
    }
}
