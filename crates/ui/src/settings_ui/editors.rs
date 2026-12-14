//! Dedicated Settings editors: tab-bar pictures, layout thumbnails, group presets, the
//! shortcut list with its key recorder, the TERM field and the settings-file buttons.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, PathPromptOptions, SharedString, Styled, Window, div,
    prelude::*, px, rgb,
};
use model::GroupColor;
use model::settings::{GroupPreset, Settings, TabPosition};
use serde_json::Value;

use super::SettingsScreen;
use super::controls::{self, text_button};
use crate::keymap;
use crate::status_bar::group_hex;

/// Vertical / Horizontal, picked from two small pictures.
pub fn tab_position(settings: &Settings, cx: &mut Context<SettingsScreen>) -> AnyElement {
    let current = settings.tabs.position;
    let picture = |position: TabPosition, label: &'static str, value: &'static str| {
        let selected = position == current;
        let frame = div()
            .w(px(96.))
            .h(px(60.))
            .rounded(px(6.))
            .overflow_hidden()
            .border_2()
            .border_color(rgb(if selected {
                theme::accent()
            } else {
                theme::border::control()
            }))
            .bg(rgb(theme::terminal::background()))
            .flex();
        let frame = match position {
            TabPosition::Vertical => frame
                .child(
                    div()
                        .w(px(26.))
                        .h_full()
                        .bg(rgb(theme::bg::sidebar()))
                        .p(px(4.))
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .children((0..4).map(|i| {
                            div().h(px(5.)).rounded(px(2.)).bg(rgb(if i == 0 {
                                theme::accent()
                            } else {
                                theme::border::control()
                            }))
                        })),
                )
                .child(div().flex_1()),
            TabPosition::Horizontal => frame.flex_col().child(
                div()
                    .h(px(14.))
                    .w_full()
                    .bg(rgb(theme::bg::sidebar()))
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .children((0..4).map(|i| {
                        div().w(px(16.)).h(px(6.)).rounded(px(2.)).bg(rgb(if i == 0 {
                            theme::accent()
                        } else {
                            theme::border::control()
                        }))
                    })),
            ),
        };
        div()
            .id(SharedString::from(format!("tab-position-{value}")))
            .debug_selector(move || format!("tab-position-{value}"))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .cursor_pointer()
            .on_click(cx.listener(move |s, _, _, cx| s.set_path("tabs.position", Value::from(value), cx)))
            .child(frame)
            .child(
                div()
                    .text_size(px(theme::size::UI_FONT_SMALL + 1.))
                    .text_color(rgb(if selected {
                        theme::text::primary()
                    } else {
                        theme::text::secondary()
                    }))
                    .child(label),
            )
    };
    div()
        .flex()
        .gap(px(12.))
        .child(picture(TabPosition::Vertical, "Vertical", "vertical"))
        .child(picture(TabPosition::Horizontal, "Horizontal", "horizontal"))
        .into_any_element()
}

/// Most tabs on screen, picked from four layout thumbnails.
pub fn max_on_screen(settings: &Settings, cx: &mut Context<SettingsScreen>) -> AnyElement {
    let current = settings.tabs.max_on_screen;
    div()
        .flex()
        .gap(px(8.))
        .children((1u8..=4).map(|n| {
            let selected = n == current;
            let cell = || div().flex_1().rounded(px(2.)).bg(rgb(theme::border::control()));
            let inner = match n {
                1 => div().size_full().flex().child(cell()),
                2 => div().size_full().flex().gap(px(2.)).child(cell()).child(cell()),
                3 => div().size_full().flex().gap(px(2.)).child(cell()).child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(cell())
                        .child(cell()),
                ),
                _ => div()
                    .size_full()
                    .flex()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(cell())
                            .child(cell()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(cell())
                            .child(cell()),
                    ),
            };
            div()
                .id(SharedString::from(format!("max-shown-{n}")))
                .debug_selector(move || format!("max-shown-{n}"))
                .w(px(44.))
                .h(px(32.))
                .p(px(3.))
                .rounded(px(5.))
                .border_2()
                .border_color(rgb(if selected {
                    theme::accent()
                } else {
                    theme::border::divider()
                }))
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, _, cx| s.set_path("tabs.maxOnScreen", Value::from(n), cx)))
                .child(inner)
        }))
        .into_any_element()
}

/// The preset list: colour swatch (click to change), name, folder, remove; plus Add.
pub fn group_presets(
    settings: &Settings,
    screen: &SettingsScreen,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let presets = settings.tabs.group_presets.clone();
    let rows = presets.iter().enumerate().map(|(i, preset)| {
        let next_colour = {
            let all = GroupColor::ALL;
            let at = all.iter().position(|c| *c == preset.color).unwrap_or(0);
            all[(at + 1) % all.len()]
        };
        let folder = preset
            .folder
            .as_ref()
            .map(|f| crate::workspace::display_path(f))
            .unwrap_or_else(|| "No folder".into());
        div()
            .debug_selector(move || format!("preset-{i}"))
            .px(px(16.))
            .py(px(8.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .id(("preset-colour", i))
                    .size(px(18.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(group_hex(preset.color)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.change(cx, |st| {
                            if let Some(p) = st.tabs.group_presets.get_mut(i) {
                                p.color = next_colour;
                            }
                        })
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(28.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(theme::radius::BUTTON))
                    .bg(rgb(theme::bg::input()))
                    .border_1()
                    .border_color(rgb(theme::border::control()))
                    .children(screen.preset_fields.get(i).cloned()),
            )
            .child(
                div()
                    .id(("preset-folder", i))
                    .max_w(px(180.))
                    .truncate()
                    .cursor_pointer()
                    .text_color(rgb(theme::text::muted()))
                    .hover(|s| s.text_color(rgb(theme::text::primary())))
                    .on_click(cx.listener(move |_, _, window, cx| choose_preset_folder(i, window, cx)))
                    .child(folder),
            )
            .child(
                div()
                    .id(("preset-remove", i))
                    .debug_selector(move || format!("preset-remove-{i}"))
                    .px(px(6.))
                    .cursor_pointer()
                    .text_color(rgb(theme::text::faint()))
                    .hover(|s| s.text_color(rgb(theme::status::error_text())))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.change(cx, |st| {
                            if i < st.tabs.group_presets.len() {
                                st.tabs.group_presets.remove(i);
                            }
                        })
                    }))
                    .child("✕"),
            )
    });
    div()
        .flex()
        .flex_col()
        .children(rows)
        .child(div().px(px(16.)).py(px(10.)).child(
            text_button("preset-add", "+ Add preset", false).on_click(cx.listener(|s, _, _, cx| {
                s.change(cx, |st| {
                    let n = st.tabs.group_presets.len();
                    st.tabs.group_presets.push(GroupPreset {
                        name: format!("Preset {}", n + 1),
                        color: GroupColor::ALL[n % GroupColor::ALL.len()],
                        folder: None,
                    });
                })
            })),
        ))
        .into_any_element()
}

fn choose_preset_folder(index: usize, window: &mut Window, cx: &mut Context<SettingsScreen>) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Choose".into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        if let Ok(Ok(Some(paths))) = paths.await
            && let Some(folder) = paths.into_iter().next()
        {
            let _ = this.update(cx, |s, cx| {
                s.change(cx, |st| {
                    if let Some(p) = st.tabs.group_presets.get_mut(index) {
                        p.folder = Some(folder);
                    }
                })
            });
        }
    })
    .detach();
}

/// AgCLI's shortcuts: each with its keys, Change (records the next key press) and Reset.
pub fn shortcuts(screen: &SettingsScreen, cx: &mut Context<SettingsScreen>) -> AnyElement {
    let defaults = keymap::defaults();
    let merged = keymap::merge(defaults.clone(), screen.user_keymap.clone());
    let list = keymap::shortcuts(&merged);
    let rows = list.into_iter().map(|shortcut| {
        let recording = screen
            .recording
            .as_ref()
            .is_some_and(|(a, c)| *a == shortcut.action && *c == shortcut.context);
        let changed = screen
            .user_keymap
            .iter()
            .any(|e| e.context == shortcut.context && e.action.as_deref() == Some(shortcut.action.as_str()));
        let action = shortcut.action.clone();
        let context = shortcut.context.clone();
        let (action2, context2) = (action.clone(), context.clone());
        let id_base = format!(
            "{}-{}",
            shortcut.context.clone().unwrap_or_default(),
            shortcut.action
        );
        let keys: AnyElement = if recording {
            div()
                .debug_selector(|| "key-recorder".to_owned())
                .px(px(8.))
                .h(px(24.))
                .flex()
                .items_center()
                .rounded(px(theme::radius::BUTTON))
                .border_1()
                .border_color(rgb(theme::accent()))
                .text_color(rgb(theme::accent()))
                .child("Press keys… (Esc to cancel)")
                .into_any_element()
        } else {
            div()
                .flex()
                .gap(px(4.))
                .children(shortcut.keystrokes.iter().map(|k| {
                    div()
                        .px(px(6.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .bg(rgb(theme::bg::input()))
                        .border_1()
                        .border_color(rgb(theme::border::control()))
                        .text_color(rgb(theme::text::primary()))
                        .child(keymap::display(k))
                }))
                .into_any_element()
        };
        let label = shortcut.label();
        div()
            .debug_selector({
                let id = id_base.clone();
                move || format!("shortcut-{id}")
            })
            .px(px(16.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(theme::text::primary()))
                    .child(label),
            )
            .child(keys)
            .child(
                text_button_dyn(format!("change-{id_base}"), "Change").on_click(cx.listener(
                    move |s, _, window, cx| s.start_recording(action.clone(), context.clone(), window, cx),
                )),
            )
            .when(changed, |row| {
                row.child(text_button_dyn(format!("reset-{id_base}"), "Reset").on_click(
                    cx.listener(move |s, _, _, cx| s.reset_shortcut(&action2, context2.as_deref(), cx)),
                ))
            })
    });
    div()
        .flex()
        .flex_col()
        .children(screen.record_message.clone().map(|m| {
            div()
                .debug_selector(|| "record-message".to_owned())
                .px(px(16.))
                .py(px(8.))
                .text_color(rgb(theme::status::error_text()))
                .child(m)
        }))
        .children(rows)
        .into_any_element()
}

fn text_button_dyn(id: String, label: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .h(px(24.))
        .px(px(8.))
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(theme::radius::BUTTON))
        .border_1()
        .border_color(rgb(theme::border::control()))
        .text_color(rgb(theme::text::primary()))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::selection::shown_tab())))
        .child(label)
}

/// TERM value: a text field saved on Enter.
pub fn term_field(screen: &SettingsScreen) -> AnyElement {
    div()
        .w(px(200.))
        .h(px(28.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(theme::radius::BUTTON))
        .bg(rgb(theme::bg::input()))
        .border_1()
        .border_color(rgb(theme::border::control()))
        .children(screen.term_field.clone())
        .into_any_element()
}

/// Open / Reveal in Finder / Reset all settings.
pub fn settings_file(cx: &mut Context<SettingsScreen>) -> AnyElement {
    div()
        .flex()
        .gap(px(8.))
        .child(
            controls::text_button("advanced-open-file", "Open", false)
                .on_click(|_, _, cx| crate::settings_watch::open_settings_file(cx)),
        )
        .child(
            controls::text_button("advanced-reveal-file", "Reveal in Finder", false).on_click(|_, _, cx| {
                if let Some(path) = cx
                    .try_global::<crate::settings::SettingsFile>()
                    .map(|f| f.path.clone())
                {
                    cx.reveal_path(&path);
                }
            }),
        )
        .child(
            controls::text_button("advanced-reset", "Reset all settings…", false).on_click(cx.listener(
                |_, _, window, cx| {
                    let answer = window.prompt(
                    gpui::PromptLevel::Warning,
                    "Reset all settings?",
                    Some("Every setting goes back to its default. Your tabs, groups and shortcuts are kept."),
                    &["Reset", "Cancel"],
                    cx,
                );
                    cx.spawn(async move |_, cx| {
                        if answer.await == Ok(0) {
                            cx.update(crate::settings_watch::reset_all);
                        }
                    })
                    .detach();
                },
            )),
        )
        .into_any_element()
}
