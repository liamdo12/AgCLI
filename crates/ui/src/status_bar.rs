//! The 28px status bar: focused group chip, tab title, folder, and on the right the
//! number of tabs on screen, encoding and grid size.

use gpui::{Context, FontWeight, IntoElement, ParentElement, Styled, div, prelude::*, px, rgb};
use model::{GroupColor, MAX_SHOWN};

use crate::workspace::{Workspace, display_path, display_title};

pub(crate) fn group_hex(color: GroupColor) -> u32 {
    use theme::GroupColorToken as T;
    match color {
        GroupColor::Blue => T::Blue,
        GroupColor::Cyan => T::Cyan,
        GroupColor::Green => T::Green,
        GroupColor::Orange => T::Orange,
        GroupColor::Red => T::Red,
        GroupColor::Pink => T::Pink,
        GroupColor::Purple => T::Purple,
        GroupColor::Grey => T::Grey,
    }
    .hex()
}

pub(crate) fn render(workspace: &Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let session = &workspace.session;
    let tab = session.focused_tab();
    let group = tab.group.and_then(|g| session.group(g));
    let terminal = workspace.terminal(tab.id).map(|t| t.read(cx));
    let cwd = terminal
        .and_then(|t| t.cwd().cloned())
        .unwrap_or_else(|| tab.cwd.clone());
    let grid = terminal.map(|t| {
        let size = t.core().size();
        format!("{}×{}", size.cols, size.rows)
    });
    let shown = session.layout.shown.len();
    let faint = |text: String| {
        div()
            .flex_none()
            .text_color(rgb(theme::text::faint()))
            .child(text)
    };

    div()
        .h(px(theme::size::STATUS_BAR))
        .flex_none()
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(10.))
        .bg(rgb(theme::bg::chrome()))
        .border_t_1()
        .border_color(rgb(theme::border::divider()))
        .text_size(px(theme::size::UI_FONT_SMALL))
        .text_color(rgb(theme::text::muted()))
        .when_some(
            cx.try_global::<crate::updates::UpdateAvailable>().cloned(),
            |bar, update| {
                bar.child(
                    div()
                        .id("update-available")
                        .debug_selector(|| "update-available".to_owned())
                        .flex_none()
                        .cursor_pointer()
                        .text_color(rgb(theme::accent()))
                        .on_click(move |_, _, cx| cx.open_url(&update.url))
                        .child(format!("AgCLI {} is available", update.version)),
                )
            },
        )
        .when_some(group, |bar, group| {
            bar.child(
                div()
                    .flex_none()
                    .px(px(6.))
                    .rounded(px(4.))
                    .bg(rgb(group_hex(group.color)))
                    .text_color(rgb(theme::GroupColorToken::CHIP_TEXT))
                    .font_weight(FontWeight::MEDIUM)
                    .child(group.name.clone()),
            )
        })
        .child(
            div()
                .flex_none()
                .text_color(rgb(theme::text::secondary()))
                .child(display_title(tab)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(theme::font::TERMINAL)
                .child(display_path(&cwd)),
        )
        .when_some(
            cx.try_global::<crate::settings::SettingsProblem>()
                .and_then(|p| p.0.as_ref().map(|p| p.message.clone())),
            |bar, problem| {
                bar.child(
                    div()
                        .id("settings-problem")
                        .debug_selector(|| "settings-problem".to_owned())
                        .min_w_0()
                        .max_w(px(360.))
                        .truncate()
                        .cursor_pointer()
                        .text_color(rgb(theme::status::error_text()))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::OpenSettings), cx))
                        .child(format!("settings.json: {problem}")),
                )
            },
        )
        .child(faint(format!("{shown} of {MAX_SHOWN} tabs on screen")))
        .child(faint("UTF-8".to_owned()))
        .when_some(grid, |bar, grid| bar.child(faint(grid)))
}
