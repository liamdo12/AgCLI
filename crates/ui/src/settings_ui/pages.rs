//! What each Settings page shows. Rows come from the descriptor table; settings with a
//! dedicated control (shell, font, theme) are built here.

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*, px, rgb,
};
use model::settings::{DESCRIPTORS, Section, SettingDescriptor, Settings};
use serde_json::Value;
use theme::Palette;

use super::controls::{self, card, handler, row};
use super::{SettingsScreen, editors, generic_control, matches_query, section_ready};
use crate::settings::SettingsProblem;

/// One card: a title and the settings (or special items) in it.
enum Item {
    Setting(&'static str),
    Preview,
    Themes,
    Presets,
    Shortcuts,
    SettingsFile,
    Note(&'static str),
}

fn cards(section: Section) -> Vec<(&'static str, Vec<Item>)> {
    use Item::*;
    match section {
        Section::General => vec![
            (
                "Shell",
                vec![Setting("general.shell"), Setting("general.loginShell")],
            ),
            (
                "New tabs",
                vec![
                    Setting("general.newTabFolder"),
                    Setting("general.confirmCloseRunning"),
                ],
            ),
            (
                "Startup",
                vec![Setting("general.onLaunch"), Setting("general.checkForUpdates")],
            ),
        ],
        Section::Appearance => vec![
            ("Preview", vec![Preview]),
            ("Theme", vec![Themes]),
            (
                "Text",
                vec![
                    Setting("appearance.fontFamily"),
                    Setting("appearance.fontSize"),
                    Setting("appearance.lineSpacing"),
                    Setting("appearance.ligatures"),
                ],
            ),
            (
                "Cursor",
                vec![
                    Setting("appearance.cursorShape"),
                    Setting("appearance.cursorBlink"),
                ],
            ),
        ],
        Section::TabsGroups => vec![
            (
                "Tab bar",
                vec![
                    Setting("tabs.position"),
                    Setting("tabs.hoverPreview"),
                    Setting("tabs.previewShowsOutput"),
                    Setting("tabs.previewDelay"),
                ],
            ),
            (
                "Layout",
                vec![
                    Setting("tabs.maxOnScreen"),
                    Setting("tabs.newTabPlacement"),
                    Setting("tabs.statusIcons"),
                    Setting("tabs.sidebarWidth"),
                    Setting("tabs.startCollapsed"),
                ],
            ),
            ("Group presets", vec![Presets]),
        ],
        Section::Keyboard => vec![
            (
                "Keys",
                vec![
                    Setting("keyboard.optionAsMeta"),
                    Setting("keyboard.secureKeyboardEntry"),
                ],
            ),
            ("Shortcuts", vec![Shortcuts]),
        ],
        Section::Notifications => vec![(
            "When a tab is not on screen",
            vec![
                Setting("notifications.bellHidden"),
                Setting("notifications.bounceDock"),
                Setting("notifications.longCommand"),
                Setting("notifications.longCommandSeconds"),
                Setting("notifications.collapsedGroupAttention"),
            ],
        )],
        Section::Advanced => vec![
            (
                "Back up and move settings",
                vec![Note(
                    "Export and Import of your settings arrive in an upcoming update.",
                )],
            ),
            (
                "Scrollback",
                vec![Setting("advanced.scrollback"), Setting("advanced.memoryCapMb")],
            ),
            (
                "Terminal",
                vec![Setting("advanced.term"), Setting("advanced.shellIntegration")],
            ),
            ("Diagnostics", vec![Setting("advanced.diagnostics")]),
            ("Settings file", vec![SettingsFile]),
        ],
        Section::ClaudeCode => Vec::new(),
    }
}

/// A note shown with settings whose effect arrives in a later milestone.
fn pending_note(path: &str) -> Option<&'static str> {
    match path {
        "tabs.position" => {
            Some("Horizontal tabs arrive in an upcoming update; your choice is saved until then.")
        }
        "tabs.hoverPreview" | "tabs.previewShowsOutput" | "tabs.previewDelay" => {
            Some("Tab hover previews arrive in the next update.")
        }
        "advanced.memoryCapMb" => Some("Enforced once compressed scrollback arrives."),
        "advanced.scrollback" => Some("Applies to every open tab at once."),
        "advanced.term" | "advanced.shellIntegration" | "general.shell" | "general.loginShell" => {
            Some("Applies to new tabs.")
        }
        _ => None,
    }
}

pub fn page(
    section: Section,
    settings: &Settings,
    state: &SettingsScreen,
    window: &mut Window,
    cx: &mut Context<SettingsScreen>,
) -> Vec<AnyElement> {
    if !section_ready(section) {
        return vec![coming_next(section)];
    }
    cards(section)
        .into_iter()
        .map(|(title, items)| {
            let rows = items
                .into_iter()
                .map(|item| match item {
                    Item::Setting(path) => setting_row(path, settings, state, window, cx),
                    Item::Preview => preview(settings),
                    Item::Themes => theme_cards(settings, state, cx),
                    Item::Presets => editors::group_presets(settings, state, cx),
                    Item::Shortcuts => editors::shortcuts(state, cx),
                    Item::SettingsFile => controls::row(
                        "advanced.settingsFile",
                        "Settings file",
                        "settings.json in the data folder.",
                        editors::settings_file(cx),
                    ),
                    Item::Note(text) => note(text),
                })
                .collect();
            card(title, rows)
        })
        .collect()
}

/// Matching rows from every built page, grouped by section.
pub fn search_results(
    query: &str,
    settings: &Settings,
    state: &SettingsScreen,
    window: &mut Window,
    cx: &mut Context<SettingsScreen>,
) -> Vec<AnyElement> {
    Section::ALL
        .into_iter()
        .filter(|s| section_ready(*s))
        .filter_map(|section| {
            let rows: Vec<AnyElement> = DESCRIPTORS
                .iter()
                .filter(|d| d.section == section && matches_query(d, query))
                .map(|d| setting_row(d.path, settings, state, window, cx))
                .collect();
            (!rows.is_empty()).then(|| card(section.title(), rows))
        })
        .collect()
}

fn setting_row(
    path: &'static str,
    settings: &Settings,
    state: &SettingsScreen,
    window: &mut Window,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let d: &'static SettingDescriptor = SettingDescriptor::find(path).expect("descriptor exists");
    let control = match path {
        "general.shell" => Some(shell_menu(settings, state, cx)),
        "appearance.fontFamily" => Some(font_menu(settings, state, cx)),
        "appearance.theme" => Some(theme_cards(settings, state, cx)),
        "tabs.position" => Some(editors::tab_position(settings, cx)),
        "tabs.maxOnScreen" => Some(editors::max_on_screen(settings, cx)),
        "advanced.term" => Some(editors::term_field(state)),
        _ => generic_control(d, settings, state.open_dropdown, cx),
    }
    .unwrap_or_else(|| div().into_any_element());
    let _ = window;
    let description: &'static str = if path == "appearance.cursorBlink" && cx.reduce_motion() {
        "Reduce Motion is on in macOS, so the cursor does not blink."
    } else {
        match pending_note(path) {
            Some(note) => Box::leak(format!("{} {note}", d.description).into_boxed_str()),
            None => d.description,
        }
    };
    row(path, d.label, description, control)
}

fn shell_menu(settings: &Settings, state: &SettingsScreen, cx: &mut Context<SettingsScreen>) -> AnyElement {
    const PATH: &str = "general.shell";
    let default_label = format!(
        "Default ({})",
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into())
    );
    let current = settings
        .general
        .shell
        .clone()
        .unwrap_or_else(|| default_label.clone());
    let mut options = vec![(String::new(), default_label)];
    options.extend(state.shells.iter().map(|s| (s.clone(), s.clone())));
    controls::dropdown(
        PATH,
        current,
        state.open_dropdown == Some(PATH),
        options,
        handler(|s, (), window, cx| s.toggle_dropdown(PATH, window, cx)),
        handler(|s, v: String, _, cx| {
            let value = if v.is_empty() {
                Value::Null
            } else {
                Value::String(v)
            };
            s.set_path(PATH, value, cx);
        }),
        cx,
    )
}

fn font_menu(settings: &Settings, state: &SettingsScreen, cx: &mut Context<SettingsScreen>) -> AnyElement {
    const PATH: &str = "appearance.fontFamily";
    let current = settings.appearance.font_family.clone();
    let options = match &state.fonts {
        Some(fonts) => {
            let mut list: Vec<(String, String)> = fonts.iter().map(|f| (f.clone(), f.clone())).collect();
            if !fonts.contains(&current) {
                list.insert(0, (current.clone(), current.clone()));
            }
            list
        }
        None => vec![(current.clone(), format!("{current} (finding fonts…)"))],
    };
    controls::dropdown(
        PATH,
        current,
        state.open_dropdown == Some(PATH),
        options,
        handler(|s, (), window, cx| s.toggle_dropdown(PATH, window, cx)),
        handler(|s, v: String, _, cx| s.set_path(PATH, Value::String(v), cx)),
        cx,
    )
}

fn theme_cards(settings: &Settings, state: &SettingsScreen, cx: &mut Context<SettingsScreen>) -> AnyElement {
    const PATH: &str = "appearance.theme";
    let data_dir = crate::store::data_dir();
    let mut choices: Vec<(String, String, Palette, Option<Palette>)> = vec![
        ("dark".into(), "Dark".into(), Palette::DARK, None),
        ("light".into(), "Light".into(), Palette::LIGHT, None),
        (
            "system".into(),
            "Match macOS".into(),
            Palette::LIGHT,
            Some(Palette::DARK),
        ),
    ];
    for name in &state.custom_themes {
        let value = format!("custom:{name}");
        let palette = crate::appearance::palette_for(&value, true, &data_dir);
        choices.push((value, name.clone(), palette, None));
    }
    let selected = settings.appearance.theme.clone();
    div()
        .p(px(16.))
        .flex()
        .flex_wrap()
        .gap(px(12.))
        .children(choices.into_iter().map(|(value, label, palette, second)| {
            let is_selected = value == selected;
            let value_for_click = value.clone();
            div()
                .id(SharedString::from(format!("theme-{value}")))
                .debug_selector({
                    let value = value.clone();
                    move || format!("theme-{value}")
                })
                .flex()
                .flex_col()
                .gap(px(6.))
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.set_path(PATH, Value::String(value_for_click.clone()), cx)
                }))
                .child(
                    div()
                        .w(px(132.))
                        .h(px(84.))
                        .flex()
                        .rounded(px(8.))
                        .overflow_hidden()
                        .border_2()
                        .border_color(rgb(if is_selected {
                            theme::accent()
                        } else {
                            theme::border::control()
                        }))
                        // "Match macOS" shows both halves at the same width.
                        .child(
                            div()
                                .flex_1()
                                .h_full()
                                .overflow_hidden()
                                .flex()
                                .child(mini_preview(palette)),
                        )
                        .children(second.map(|p| {
                            div()
                                .flex_1()
                                .h_full()
                                .overflow_hidden()
                                .flex()
                                .child(mini_preview(p))
                        })),
                )
                .child(
                    div()
                        .text_size(px(theme::size::UI_FONT_SMALL + 1.))
                        .text_color(rgb(if is_selected {
                            theme::text::primary()
                        } else {
                            theme::text::secondary()
                        }))
                        .child(label),
                )
        }))
        .into_any_element()
}

fn mini_preview(p: Palette) -> impl IntoElement {
    let line = |w: f32, colour: u32| div().h(px(5.)).w(px(w)).rounded(px(2.)).bg(rgb(colour));
    div()
        .flex_1()
        .h_full()
        .flex()
        .min_w(px(132.))
        .child(div().w(px(22.)).h_full().bg(rgb(p.bg_sidebar)))
        .child(
            div()
                .flex_1()
                .h_full()
                .bg(rgb(p.term_background))
                .p(px(8.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(line(40., p.term_ansi[2]))
                .child(line(56., p.term_foreground))
                .child(line(30., p.term_ansi[1]))
                .child(line(46., p.term_ansi[4])),
        )
}

/// A static terminal sample drawn with the current font, spacing, cursor and theme.
fn preview(settings: &Settings) -> AnyElement {
    let p = theme::palette();
    let a = &settings.appearance;
    let span = |text: &str, colour: u32| div().text_color(rgb(colour)).child(text.to_owned());
    let line = |spans: Vec<gpui::Div>| div().flex().children(spans);
    let cursor = {
        let base = div().w(px(a.font_size * 0.6)).h(px(settings.line_height()));
        match a.cursor_shape {
            model::settings::CursorShape::Block => base.bg(rgb(p.term_cursor)),
            model::settings::CursorShape::Bar => base.child(div().w(px(2.)).h_full().bg(rgb(p.term_cursor))),
            model::settings::CursorShape::Underline => base
                .flex()
                .items_end()
                .child(div().w_full().h(px(2.)).bg(rgb(p.term_cursor))),
        }
    };
    div()
        .debug_selector(|| "appearance-preview".to_owned())
        .m(px(12.))
        .p(px(12.))
        .rounded(px(8.))
        .bg(rgb(p.term_background))
        .font_family(SharedString::from(a.font_family.clone()))
        .font_features(if a.ligatures {
            gpui::FontFeatures::default()
        } else {
            gpui::FontFeatures::disable_ligatures()
        })
        .text_size(px(a.font_size))
        .line_height(px(settings.line_height()))
        .font_weight(FontWeight::NORMAL)
        .flex()
        .flex_col()
        .child(line(vec![
            span("~/Projects/agcli", p.term_ansi[4]),
            span(" on ", p.term_foreground),
            span("main", p.term_ansi[5]),
        ]))
        .child(line(vec![
            span("$ ", p.term_ansi[2]),
            span("cargo test --workspace", p.term_foreground),
        ]))
        .child(line(vec![span(
            "test result: ok. 182 passed; 0 failed",
            p.term_ansi[2],
        )]))
        .child(line(vec![span(
            "warning: unused variable `x` -> != ==",
            p.term_ansi[3],
        )]))
        .child(line(vec![span(
            "error[E0425]: cannot find value `y`",
            p.term_ansi[1],
        )]))
        .child(line(vec![span("$ ", p.term_ansi[2])]).child(cursor))
        .into_any_element()
}

fn note(text: &'static str) -> AnyElement {
    div()
        .px(px(16.))
        .py(px(12.))
        .text_color(rgb(theme::text::muted()))
        .child(text)
        .into_any_element()
}

/// Sections whose controls arrive in a later milestone.
fn coming_next(section: Section) -> AnyElement {
    let names: Vec<&str> = DESCRIPTORS
        .iter()
        .filter(|d| d.section == section)
        .map(|d| d.label)
        .collect();
    div()
        .debug_selector(|| "coming-next".to_owned())
        .p(px(16.))
        .rounded(px(theme::radius::POPOVER - 2.))
        .bg(rgb(theme::bg::chrome()))
        .border_1()
        .border_color(rgb(theme::border::divider()))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_color(rgb(theme::text::primary()))
                .child("The controls for this page arrive in the next update."),
        )
        .child(div().text_color(rgb(theme::text::muted())).child(format!(
            "Until then you can edit these in settings.json: {}.",
            names.join(", ")
        )))
        .into_any_element()
}

/// The problem with settings.json, if any: blocking problems offer Open and Reset.
pub fn banner(cx: &mut Context<SettingsScreen>) -> Option<AnyElement> {
    let problem = cx.try_global::<SettingsProblem>().and_then(|p| p.0.clone())?;
    let colour = if problem.blocking {
        theme::status::error_text()
    } else {
        theme::text::secondary()
    };
    Some(
        div()
            .debug_selector(|| "settings-banner".to_owned())
            .p(px(12.))
            .rounded(px(theme::radius::BUTTON + 2.))
            .border_1()
            .border_color(rgb(if problem.blocking { theme::status::error() } else { theme::border::control() }))
            .bg(rgb(theme::bg::chrome()))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().text_color(rgb(colour)).child(problem.message.clone()))
            .when(problem.blocking, |d| {
                d.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            controls::text_button("banner-open-file", "Open settings.json", true)
                                .on_click(|_, _, cx| crate::settings_watch::open_settings_file(cx)),
                        )
                        .child(controls::text_button("banner-reset", "Reset to defaults", false).on_click(
                            cx.listener(|_, _, window, cx| {
                                let answer = window.prompt(
                                    gpui::PromptLevel::Warning,
                                    "Reset all settings?",
                                    Some("Your settings.json is copied to settings.json.broken.bak first. Tabs and groups are kept."),
                                    &["Reset", "Cancel"],
                                    cx,
                                );
                                cx.spawn(async move |_, cx| {
                                    if answer.await == Ok(0) {
                                        cx.update(crate::settings_watch::reset_all);
                                    }
                                })
                                .detach();
                            }),
                        )),
                )
            })
            .into_any_element(),
    )
}
