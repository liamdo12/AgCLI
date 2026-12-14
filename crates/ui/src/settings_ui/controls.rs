//! Reusable Settings controls: switch, segmented control, stepper, slider, dropdown,
//! plus the row and card that hold them. Each control takes a handler that runs on the
//! settings screen entity.

use gpui::{
    AnyElement, Context, ElementId, FontWeight, IntoElement, MouseButton, ParentElement, SharedString,
    Styled, Window, anchored, deferred, div, point, prelude::*, px, rgb,
};

use super::SettingsScreen;

pub type Handler<T> = std::rc::Rc<dyn Fn(&mut SettingsScreen, T, &mut Window, &mut Context<SettingsScreen>)>;

pub fn handler<T: 'static>(
    f: impl Fn(&mut SettingsScreen, T, &mut Window, &mut Context<SettingsScreen>) + 'static,
) -> Handler<T> {
    std::rc::Rc::new(f)
}

fn id(base: &str, part: impl std::fmt::Display) -> ElementId {
    SharedString::from(format!("{base}-{part}")).into()
}

/// An on/off switch.
pub fn switch(
    path: &'static str,
    on: bool,
    toggle: Handler<bool>,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let track = if on {
        theme::accent()
    } else {
        theme::border::control()
    };
    div()
        .id(id("switch", path))
        .debug_selector(move || format!("switch-{path}"))
        .w(px(36.))
        .h(px(20.))
        .flex_none()
        .rounded_full()
        .bg(rgb(track))
        .p(px(2.))
        .flex()
        .when(on, |d| d.justify_end())
        .cursor_pointer()
        .on_click(cx.listener(move |screen, _, window, cx| toggle(screen, !on, window, cx)))
        .child(div().size(px(16.)).rounded_full().bg(rgb(0xFFFFFF)))
        .into_any_element()
}

/// A row of mutually exclusive buttons.
pub fn segmented(
    path: &'static str,
    options: &'static [(&'static str, &'static str)],
    selected: &str,
    select: Handler<&'static str>,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(theme::radius::BUTTON + 2.))
        .bg(rgb(theme::bg::input()))
        .border_1()
        .border_color(rgb(theme::border::control()))
        .children(options.iter().map(|(value, label)| {
            let is_selected = *value == selected;
            let select = select.clone();
            div()
                .id(id(path, value))
                .debug_selector(move || format!("choice-{path}-{value}"))
                .px(px(10.))
                .h(px(24.))
                .flex()
                .items_center()
                .rounded(px(theme::radius::BUTTON))
                .text_size(px(theme::size::UI_FONT_SMALL + 1.))
                .text_color(rgb(if is_selected {
                    theme::text::primary()
                } else {
                    theme::text::muted()
                }))
                .when(is_selected, |d| d.bg(rgb(theme::selection::focused_tab())))
                .when(!is_selected, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(rgb(theme::selection::shown_tab())))
                        .on_click(cx.listener(move |screen, _, window, cx| select(screen, value, window, cx)))
                })
                .child(*label)
        }))
        .into_any_element()
}

fn small_button(element_id: ElementId, label: &'static str, enabled: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(element_id)
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(theme::radius::BUTTON))
        .border_1()
        .border_color(rgb(theme::border::control()))
        .text_color(rgb(if enabled {
            theme::text::primary()
        } else {
            theme::text::faint()
        }))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(rgb(theme::selection::shown_tab())))
        })
        .child(label)
}

/// A number control's current value and limits.
#[derive(Clone, Copy, Debug)]
pub struct NumberRange {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

/// − value + with the value shown between the buttons.
pub fn stepper(
    path: &'static str,
    range: NumberRange,
    shown: String,
    set: Handler<f64>,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let NumberRange {
        value,
        min,
        max,
        step,
    } = range;
    let down = (value - step).max(min);
    let up = (value + step).min(max);
    let set_down = set.clone();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .child(
            small_button(id("dec", path), "−", value > min)
                .debug_selector(move || format!("dec-{path}"))
                .when(value > min, |d| {
                    d.on_click(cx.listener(move |screen, _, window, cx| set_down(screen, down, window, cx)))
                }),
        )
        .child(
            div()
                .min_w(px(44.))
                .flex()
                .justify_center()
                .text_color(rgb(theme::text::primary()))
                .child(shown),
        )
        .child(
            small_button(id("inc", path), "+", value < max)
                .debug_selector(move || format!("inc-{path}"))
                .when(value < max, |d| {
                    d.on_click(cx.listener(move |screen, _, window, cx| set(screen, up, window, cx)))
                }),
        )
        .into_any_element()
}

/// A track of `steps` positions; click or drag to pick one.
pub fn slider(
    path: &'static str,
    range: NumberRange,
    shown: String,
    set: Handler<f64>,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let NumberRange {
        value,
        min,
        max,
        step,
    } = range;
    let steps = ((max - min) / step).round() as usize;
    let current = (((value - min) / step).round() as usize).min(steps);
    let zones = (0..=steps).map(|i| {
        let v = min + step * i as f64;
        let filled = i <= current;
        let set_click = set.clone();
        let set_drag = set.clone();
        div()
            .id(id(path, i))
            .flex_1()
            .h_full()
            .flex()
            .items_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |screen, _, window, cx| set_click(screen, v, window, cx)),
            )
            .on_mouse_move(cx.listener(move |screen, e: &gpui::MouseMoveEvent, window, cx| {
                if e.pressed_button == Some(MouseButton::Left) && i != current {
                    set_drag(screen, v, window, cx);
                }
            }))
            .child(div().w_full().h(px(4.)).bg(rgb(if filled {
                theme::accent()
            } else {
                theme::border::control()
            })))
            .when(i == current, |d| {
                d.child(
                    div()
                        .absolute()
                        .size(px(14.))
                        .rounded_full()
                        .bg(rgb(0xFFFFFF))
                        .border_1()
                        .border_color(rgb(theme::border::control())),
                )
            })
    });
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .debug_selector(move || format!("slider-{path}"))
                .w(px(180.))
                .h(px(20.))
                .flex()
                .children(zones),
        )
        .child(
            div()
                .min_w(px(40.))
                .text_color(rgb(theme::text::primary()))
                .child(shown),
        )
        .into_any_element()
}

/// A button showing the current choice; when open, a scrollable list below it.
pub fn dropdown(
    path: &'static str,
    current: String,
    open: bool,
    options: Vec<(String, String)>,
    toggle: Handler<()>,
    select: Handler<String>,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let button = div()
        .id(id("dropdown", path))
        .debug_selector(move || format!("dropdown-{path}"))
        .min_w(px(180.))
        .max_w(px(280.))
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(theme::radius::BUTTON))
        .bg(rgb(theme::bg::input()))
        .border_1()
        .border_color(rgb(theme::border::control()))
        .cursor_pointer()
        .on_click(cx.listener(move |screen, _, window, cx| toggle(screen, (), window, cx)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(rgb(theme::text::primary()))
                .child(current),
        )
        .child(div().text_color(rgb(theme::text::faint())).child("▾"));
    let list = open.then(|| {
        deferred(
            anchored().offset(point(px(0.), px(32.))).child(
                div()
                    .id(id("dropdown-list", path))
                    .occlude()
                    .w(px(280.))
                    .max_h(px(280.))
                    .overflow_y_scroll()
                    .p(px(4.))
                    .rounded(px(theme::radius::BUTTON + 2.))
                    .bg(rgb(theme::bg::popover()))
                    .border_1()
                    .border_color(rgb(theme::border::popover()))
                    .shadow_lg()
                    .on_mouse_down_out(cx.listener(|screen, _, _, cx| {
                        screen.open_dropdown = None;
                        cx.notify();
                    }))
                    .children(options.into_iter().enumerate().map(|(i, (value, label))| {
                        let select = select.clone();
                        div()
                            .id(id(path, format!("option-{i}")))
                            .debug_selector({
                                let label = label.clone();
                                move || format!("option-{path}-{label}")
                            })
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(theme::radius::BUTTON))
                            .cursor_pointer()
                            .text_color(rgb(theme::text::primary()))
                            .hover(|s| s.bg(rgb(theme::selection::focused_tab())))
                            .on_click(cx.listener(move |screen, _, window, cx| {
                                select(screen, value.clone(), window, cx)
                            }))
                            .child(div().truncate().child(label))
                    })),
            ),
        )
        .with_priority(1)
    });
    div().relative().child(button).children(list).into_any_element()
}

/// Label and description on the left, one control on the right.
pub fn row(
    path: &'static str,
    label: &'static str,
    description: &'static str,
    control: AnyElement,
) -> AnyElement {
    div()
        .id(id("row", path))
        .debug_selector(move || format!("row-{path}"))
        .w_full()
        .min_h(px(52.))
        .px(px(16.))
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_color(rgb(theme::text::primary())).child(label))
                .child(
                    div()
                        .text_size(px(theme::size::UI_FONT_SMALL + 1.))
                        .text_color(rgb(theme::text::muted()))
                        .child(description),
                ),
        )
        .child(control)
        .into_any_element()
}

/// A titled group of rows with dividers between them.
pub fn card(title: &'static str, rows: Vec<AnyElement>) -> AnyElement {
    let count = rows.len();
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .px(px(4.))
                .text_size(px(theme::size::UI_FONT_SMALL + 1.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text::muted()))
                .child(title),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .rounded(px(theme::radius::POPOVER - 2.))
                .bg(rgb(theme::bg::chrome()))
                .border_1()
                .border_color(rgb(theme::border::divider()))
                .children(rows.into_iter().enumerate().map(move |(i, r)| {
                    div()
                        .when(i + 1 < count, |d| {
                            d.border_b_1().border_color(rgb(theme::border::divider()))
                        })
                        .child(r)
                })),
        )
        .into_any_element()
}

/// Plain text button (Open settings.json, Reset, Back to terminal).
pub fn text_button(
    element_id: &'static str,
    label: &'static str,
    primary: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(element_id)
        .debug_selector(move || element_id.to_owned())
        .h(px(28.))
        .px(px(12.))
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(theme::radius::BUTTON))
        .border_1()
        .border_color(rgb(theme::border::control()))
        .when(primary, |d| d.bg(rgb(theme::accent())).text_color(rgb(0xFFFFFF)))
        .when(!primary, |d| d.text_color(rgb(theme::text::primary())))
        .cursor_pointer()
        .hover(|s| s.opacity(0.85))
        .child(label)
}
