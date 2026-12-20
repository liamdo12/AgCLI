//! The tab area: 1–4 tiled panels with draggable gutters. Layouts follow
//! `model::panel_rects`: 1 full, 2 columns, 3 = left full height + right split,
//! 4 = 2×2. Each panel has a 32px header; the focused one is outlined in its group
//! colour when more than one tab is on screen.

use gpui::{
    AnyElement, Context, CursorStyle, DragMoveEvent, Entity, FontWeight, IntoElement, ParentElement, Render,
    SharedString, Styled, Window, div, prelude::*, px, relative, rgb,
};
use model::{Command, SplitRatios, TabId, TabStatus};

use crate::assets::icon;
use crate::sidebar::icon_el;
use crate::status_bar::group_hex;
use crate::terminal_view::TerminalView;
use crate::workspace::{Workspace, display_path, display_title};

/// Width of the invisible grab area around each 1px gutter line.
const GUTTER_GRAB: f32 = 5.0;

/// Which split a gutter resizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    Columns,
    LeftRows,
    RightRows,
}

/// Drag payload for a gutter. It renders nothing; the panels resize live instead.
#[derive(Clone, Copy, Debug)]
pub struct GutterDrag(pub Split);

impl Render for GutterDrag {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

pub(crate) fn render(
    workspace: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let layout = &workspace.session.layout;
    let shown = layout.shown.clone();
    let ratios = layout.ratios;
    let mut panels: Vec<AnyElement> = shown
        .iter()
        .map(|tab| panel(workspace, *tab, shown.len(), window, cx).into_any_element())
        .collect();
    let mut take = || panels.remove(0);

    let body: AnyElement = match shown.len() {
        1 => take(),
        2 => {
            let left = take();
            let right = take();
            row(ratios.columns, left, right)
        }
        3 => {
            let left = take();
            let top = take();
            let bottom = take();
            row(
                ratios.columns,
                left,
                column(ratios.right_rows, Split::RightRows, top, bottom),
            )
        }
        _ => {
            let tl = take();
            let tr = take();
            let bl = take();
            let br = take();
            row(
                ratios.columns,
                column(ratios.left_rows, Split::LeftRows, tl, bl),
                column(ratios.right_rows, Split::RightRows, tr, br),
            )
        }
    };

    div()
        .id("tab-area")
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .bg(rgb(theme::terminal::background()))
        .on_drag_move::<GutterDrag>(cx.listener(move |ws, e: &DragMoveEvent<GutterDrag>, window, cx| {
            let split = e.drag(cx).0;
            let b = e.bounds;
            let p = e.event.position;
            let fraction = |v: f32| v.clamp(0.0, 1.0);
            let mut r: SplitRatios = ws.session.layout.ratios;
            match split {
                Split::Columns => r.columns = fraction(f32::from(p.x - b.origin.x) / f32::from(b.size.width)),
                Split::LeftRows => {
                    r.left_rows = fraction(f32::from(p.y - b.origin.y) / f32::from(b.size.height))
                }
                Split::RightRows => {
                    r.right_rows = fraction(f32::from(p.y - b.origin.y) / f32::from(b.size.height))
                }
            }
            ws.apply(Command::SetRatios(r), window, cx);
        }))
        .child(body)
}

fn row(ratio: f32, left: AnyElement, right: AnyElement) -> AnyElement {
    div()
        .size_full()
        .flex()
        .child(
            div()
                .h_full()
                .w(relative(ratio))
                .min_w_0()
                .flex_none()
                .child(left),
        )
        .child(gutter(Split::Columns))
        .child(div().h_full().flex_1().min_w_0().child(right))
        .into_any_element()
}

fn column(ratio: f32, split: Split, top: AnyElement, bottom: AnyElement) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(div().w_full().h(relative(ratio)).min_h_0().flex_none().child(top))
        .child(gutter(split))
        .child(div().w_full().flex_1().min_h_0().child(bottom))
        .into_any_element()
}

/// A 1px divider with a wider invisible grab area for resizing.
fn gutter(split: Split) -> impl IntoElement {
    let vertical = split == Split::Columns;
    let id: SharedString = format!("gutter-{split:?}").into();
    div()
        .id(id)
        .debug_selector(move || format!("gutter-{split:?}"))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .map(|d| {
            if vertical {
                d.w(px(GUTTER_GRAB)).h_full().flex_row()
            } else {
                d.h(px(GUTTER_GRAB)).w_full().flex_col()
            }
        })
        .cursor(if vertical {
            CursorStyle::ResizeLeftRight
        } else {
            CursorStyle::ResizeUpDown
        })
        .on_drag(GutterDrag(split), |d: &GutterDrag, _, _, cx| cx.new(|_| *d))
        .child(div().bg(rgb(theme::border::divider())).map(|d| {
            if vertical {
                d.w(px(1.)).h_full()
            } else {
                d.h(px(1.)).w_full()
            }
        }))
}

fn status_dot(status: TabStatus) -> impl IntoElement {
    let colour = match status {
        TabStatus::Running => theme::status::running(),
        TabStatus::Error { .. } | TabStatus::Failed => theme::status::error(),
        TabStatus::Bell | TabStatus::NeedsYou => theme::status::bell(),
        TabStatus::Idle | TabStatus::Done => theme::status::idle(),
    };
    div().size(px(7.)).flex_none().rounded_full().bg(rgb(colour))
}

/// Colour that marks a tab: its group's colour, or blue for ungrouped tabs.
pub(crate) fn accent_for(workspace: &Workspace, tab: TabId) -> u32 {
    workspace
        .session
        .tab(tab)
        .and_then(|t| t.group)
        .and_then(|g| workspace.session.group(g))
        .map_or(theme::GroupColorToken::Blue.hex(), |g| group_hex(g.color))
}

fn panel(
    workspace: &Workspace,
    tab: TabId,
    count: usize,
    _window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let session = &workspace.session;
    let focused = session.layout.focused == tab;
    let Some(t) = session.tab(tab) else { return div() };
    let group = t.group.and_then(|g| session.group(g));
    let cwd = workspace
        .terminal(tab)
        .and_then(|s| s.read(cx).cwd().cloned())
        .unwrap_or_else(|| t.cwd.clone());
    let multi = count > 1;
    let accent = accent_for(workspace, tab);
    let view: Option<Entity<TerminalView>> = workspace.view(tab);

    let header = div()
        .id(("panel-header", tab.0))
        .h(px(theme::size::PANEL_HEADER))
        .flex_none()
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .bg(rgb(if focused && multi {
            theme::selection::focused_panel_header()
        } else {
            theme::bg::chrome()
        }))
        .border_b_1()
        .border_color(rgb(theme::border::divider()))
        .text_size(px(theme::size::UI_FONT))
        .on_click(cx.listener(move |ws, _, window, cx| ws.activate_tab(tab, window, cx)))
        .on_mouse_down(
            gpui::MouseButton::Right,
            cx.listener(move |ws, e: &gpui::MouseDownEvent, _, cx| ws.open_tab_menu(tab, e.position, cx)),
        )
        .child(status_dot(t.status))
        .child(
            div()
                .flex_none()
                .max_w(px(260.))
                .truncate()
                .text_color(rgb(if focused {
                    theme::text::primary()
                } else {
                    theme::text::secondary()
                }))
                .child(display_title(t)),
        )
        .when(multi, |h| {
            h.when_some(group, |h, g| {
                h.child(
                    div()
                        .flex_none()
                        .px(px(6.))
                        .rounded(px(4.))
                        .bg(rgb(group_hex(g.color)))
                        .text_size(px(theme::size::UI_FONT_SMALL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::GroupColorToken::CHIP_TEXT))
                        .child(g.name.clone()),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(theme::font::TERMINAL)
                    .text_size(px(theme::size::UI_FONT_SMALL))
                    .text_color(rgb(theme::text::faint()))
                    .child(display_path(&cwd)),
            )
            .child(
                div()
                    .id(("panel-hide", tab.0))
                    .flex_none()
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::radius::BUTTON))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::selection::focused_tab())))
                    .tooltip(|window, cx| crate::tooltip::Tooltip::text("Hide from screen (⌘⇧W)", window, cx))
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        cx.stop_propagation();
                        ws.apply(Command::HideFromScreen(tab), window, cx);
                        ws.focus_terminal(window, cx);
                    }))
                    .child(icon_el(icon::CLOSE, theme::text::muted(), 12.)),
            )
        });

    div()
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .child(header)
        .child(
            div()
                .flex_1()
                .min_h_0()
                // Cached: a panel whose terminal did not change reuses its last frame.
                .children(view.map(|v| v.cached(gpui::StyleRefinement::default().size_full()))),
        )
        .when_some(workspace.failure(tab), |d, message| {
            d.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(theme::status::error_text()))
                    .child(message),
            )
        })
        .when(focused && multi, |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .border_1()
                    .border_color(rgb(accent)),
            )
        })
}
