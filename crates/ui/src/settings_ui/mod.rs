//! The Settings screen (⌘, / ⚙ / app menu). It replaces the tab area until "Back to
//! terminal" or Esc. Left: search and sections. Right: the page's cards. Every change
//! applies at once to all open tabs and is saved to settings.json shortly after.

mod controls;
mod pages;

use std::time::Duration;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Task, Window, div, prelude::*, px, rgb,
};
use model::settings::{Control, DESCRIPTORS, Section, SettingDescriptor};
use serde_json::Value;

use crate::settings::{Settings, SettingsProblem};
use crate::settings_watch::{self, SaveBlocked};
use crate::text_field::{TextField, TextFieldEvent};

pub use controls::{Handler, handler};

/// Key context while the Settings screen has focus (Esc goes back).
pub const SETTINGS_KEY_CONTEXT: &str = "Settings";

gpui::actions!(
    settings_screen,
    [
        /// Leave the Settings screen.
        CloseSettings,
    ]
);

/// Sections whose pages are built; the others list their keys and point to settings.json
/// until their milestone adds controls.
pub fn section_ready(section: Section) -> bool {
    matches!(section, Section::General | Section::Appearance)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    Close,
}

pub struct SettingsScreen {
    focus: FocusHandle,
    pub(crate) section: Section,
    search: Entity<TextField>,
    query: String,
    /// Path of the dropdown that is open.
    pub(crate) open_dropdown: Option<&'static str>,
    toast: Option<SharedString>,
    toast_task: Option<Task<()>>,
    /// Monospaced fonts found on this Mac (filled in the background on first use).
    pub(crate) fonts: Option<Vec<String>>,
    fonts_task: Option<Task<()>>,
    pub(crate) shells: Vec<String>,
    pub(crate) custom_themes: Vec<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SettingsEvent> for SettingsScreen {}

impl Focusable for SettingsScreen {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SettingsScreen {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextField::new("", "Search settings", cx));
        let subscriptions = vec![
            cx.subscribe(&search, |screen, _, event: &TextFieldEvent, cx| match event {
                TextFieldEvent::Changed(text) => {
                    screen.query = text.clone();
                    cx.notify();
                }
                TextFieldEvent::Cancelled => cx.emit(SettingsEvent::Close),
                TextFieldEvent::Confirmed(_) => {}
            }),
            cx.observe_global::<Settings>(|_, cx| cx.notify()),
            cx.observe_global::<SettingsProblem>(|_, cx| cx.notify()),
        ];
        Self {
            focus: cx.focus_handle(),
            section: Section::General,
            search,
            query: String::new(),
            open_dropdown: None,
            toast: None,
            toast_task: None,
            fonts: None,
            fonts_task: None,
            shells: login_shells(),
            custom_themes: crate::appearance::custom_themes(&crate::store::data_dir()),
            _subscriptions: subscriptions,
        }
    }

    pub fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |field, cx| field.focus_and_select_all(window, cx));
    }

    pub(crate) fn show_section(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        self.open_dropdown = None;
        cx.notify();
    }

    /// Applies a change made with a control and shows the confirmation.
    pub(crate) fn change(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut model::settings::Settings),
    ) {
        self.open_dropdown = None;
        let message: SharedString = match settings_watch::update(cx, change) {
            Ok(tabs) => match tabs {
                1 => "Saved, applied to 1 open tab".into(),
                n => format!("Saved, applied to {n} open tabs").into(),
            },
            Err(SaveBlocked::FileNotWritable) => "Not saved: fix settings.json or reset it first".into(),
        };
        self.toast = Some(message);
        self.toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |screen, cx| {
                screen.toast = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Sets one setting by its path from a JSON value (used by the generic controls).
    pub(crate) fn set_path(&mut self, path: &'static str, value: Value, cx: &mut Context<Self>) {
        self.change(cx, |settings| {
            let mut doc = serde_json::to_value(&*settings).expect("settings serialize");
            if let Some((section, key)) = path.split_once('.') {
                doc[section][key] = value;
            }
            if let Ok(next) = serde_json::from_value(doc) {
                *settings = next;
            }
        });
    }

    pub(crate) fn toggle_dropdown(
        &mut self,
        path: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dropdown = if self.open_dropdown == Some(path) {
            None
        } else {
            Some(path)
        };
        if path == "appearance.fontFamily" && self.fonts.is_none() && self.fonts_task.is_none() {
            self.load_fonts(window, cx);
        }
        cx.notify();
    }

    /// Lists installed monospaced fonts on a background thread (measuring every font
    /// on the main thread would stall the UI).
    fn load_fonts(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let text_system = cx.text_system().clone();
        let task = cx.background_executor().spawn(async move {
            let mut names = text_system.all_font_names();
            names.sort();
            names.dedup();
            let size = px(13.);
            names
                .into_iter()
                .filter(|name| {
                    let font = gpui::font(SharedString::from(name.clone()));
                    let id = text_system.resolve_font(&font);
                    let width = |c| text_system.advance(id, size, c).map(|s| f32::from(s.width)).ok();
                    matches!((width('i'), width('W'), width('m')), (Some(a), Some(b), Some(c))
                        if a > 0.0 && (a - b).abs() < 0.01 && (a - c).abs() < 0.01)
                })
                .collect::<Vec<_>>()
        });
        self.fonts_task = Some(cx.spawn(async move |this, cx| {
            let fonts = task.await;
            let _ = this.update(cx, |screen, cx| {
                screen.fonts = Some(fonts);
                screen.fonts_task = None;
                cx.notify();
            });
        }));
    }

    fn close(&mut self, _: &CloseSettings, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(SettingsEvent::Close);
    }
}

/// Shells from `/etc/shells`, plus `$SHELL` if it isn't listed.
fn login_shells() -> Vec<String> {
    let mut shells: Vec<String> = std::fs::read_to_string("/etc/shells")
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with('/'))
        .map(str::to_owned)
        .collect();
    if let Ok(own) = std::env::var("SHELL")
        && !own.is_empty()
        && !shells.contains(&own)
    {
        shells.insert(0, own);
    }
    shells
}

/// The value of `section.key` in the settings.
pub(crate) fn value_at(settings: &model::settings::Settings, path: &str) -> Value {
    let doc = serde_json::to_value(settings).expect("settings serialize");
    match path.split_once('.') {
        Some((section, key)) => doc[section][key].clone(),
        None => Value::Null,
    }
}

/// A generic control for a descriptor whose control isn't custom.
pub(crate) fn generic_control(
    d: &'static SettingDescriptor,
    settings: &model::settings::Settings,
    open_dropdown: Option<&'static str>,
    cx: &mut Context<SettingsScreen>,
) -> Option<AnyElement> {
    let path = d.path;
    let value = value_at(settings, path);
    match d.control {
        Control::Switch => {
            let on = value.as_bool().unwrap_or(false);
            Some(controls::switch(
                path,
                on,
                handler(move |s, on, _, cx| s.set_path(path, Value::Bool(on), cx)),
                cx,
            ))
        }
        Control::Choice(options) => {
            let selected = match &value {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let set = handler(move |s: &mut SettingsScreen, v: &'static str, _, cx| {
                let json = v
                    .parse::<u64>()
                    .map(Value::from)
                    .unwrap_or_else(|_| Value::from(v));
                s.set_path(path, json, cx);
            });
            let short = options.len() <= 4 && options.iter().all(|(_, l)| l.len() <= 14);
            if short {
                Some(controls::segmented(path, options, &selected, set, cx))
            } else {
                let current = options
                    .iter()
                    .find(|(v, _)| *v == selected)
                    .map(|(_, l)| (*l).to_owned())
                    .unwrap_or(selected);
                let list = options
                    .iter()
                    .map(|(v, l)| ((*v).to_owned(), (*l).to_owned()))
                    .collect();
                let open = open_dropdown == Some(path);
                Some(controls::dropdown(
                    path,
                    current,
                    open,
                    list,
                    handler(move |s, (), window, cx| s.toggle_dropdown(path, window, cx)),
                    handler(move |s, v: String, _, cx| {
                        let json = v
                            .parse::<u64>()
                            .map(Value::from)
                            .unwrap_or_else(|_| Value::from(v));
                        s.set_path(path, json, cx);
                    }),
                    cx,
                ))
            }
        }
        Control::Stepper { min, max, step } | Control::Slider { min, max, step } => {
            let v = value.as_f64().unwrap_or(f64::from(min));
            let shown = format_number(path, v);
            let integer = value.is_u64();
            let set = handler(move |s: &mut SettingsScreen, v: f64, _, cx| {
                let json = if integer {
                    Value::from(v.round() as u64)
                } else {
                    Value::from((v * 100.0).round() / 100.0)
                };
                s.set_path(path, json, cx);
            });
            let range = controls::NumberRange {
                value: v,
                min: f64::from(min),
                max: f64::from(max),
                step: f64::from(step),
            };
            Some(match d.control {
                Control::Stepper { .. } => controls::stepper(path, range, shown, set, cx),
                _ => controls::slider(path, range, shown, set, cx),
            })
        }
        Control::Text | Control::Custom => None,
    }
}

fn format_number(path: &str, v: f64) -> String {
    match path {
        "appearance.fontSize" => format!("{v:.0} pt"),
        "appearance.lineSpacing" => format!("{v:.2}×"),
        "tabs.sidebarWidth" => format!("{v:.0} px"),
        "notifications.longCommandSeconds" => format!("{v:.0} s"),
        "advanced.memoryCapMb" => format!("{v:.0} MB"),
        p if p.ends_with("Percent") => format!("{v:.0}%"),
        _ => format!("{v}"),
    }
}

impl Render for SettingsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = crate::fuzzy::fold(self.query.trim());
        let searching = !query.is_empty();
        let nav = Section::ALL.into_iter().map(|section| {
            let selected = !searching && section == self.section;
            let count = DESCRIPTORS
                .iter()
                .filter(|d| d.section == section && section_ready(section) && matches_query(d, &query))
                .count();
            div()
                .id(SharedString::from(format!("section-{section:?}")))
                .debug_selector(move || format!("section-{section:?}"))
                .h(px(30.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(theme::radius::BUTTON))
                .cursor_pointer()
                .text_color(rgb(if selected {
                    theme::text::primary()
                } else {
                    theme::text::secondary()
                }))
                .when(selected, |d| d.bg(rgb(theme::selection::focused_tab())))
                .when(!selected, |d| {
                    d.hover(|s| s.bg(rgb(theme::selection::shown_tab())))
                })
                .on_click(cx.listener(move |screen, _, _, cx| {
                    screen.search.update(cx, |f, cx| f.set_text("", cx));
                    screen.query.clear();
                    screen.show_section(section, cx);
                }))
                .child(div().flex_1().child(section.title()))
                .when(searching && count > 0, |d| {
                    d.child(
                        div()
                            .text_color(rgb(theme::text::faint()))
                            .child(count.to_string()),
                    )
                })
        });

        let left = div()
            .w(px(240.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(12.))
            .bg(rgb(theme::bg::sidebar()))
            .border_r_1()
            .border_color(rgb(theme::border::divider()))
            .child(
                controls::text_button("back-to-terminal", "← Back to terminal", false)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
            )
            .child(
                div()
                    .h(px(30.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(theme::radius::SEARCH))
                    .bg(rgb(theme::bg::input()))
                    .border_1()
                    .border_color(rgb(theme::border::control()))
                    .child(self.search.clone()),
            )
            .child(div().flex().flex_col().gap(px(2.)).children(nav))
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(theme::size::UI_FONT_SMALL))
                    .text_color(rgb(theme::text::faint()))
                    .child("Changes save automatically to settings.json"),
            )
            .child(
                controls::text_button("open-settings-file", "Open settings.json", false)
                    .on_click(|_, _, cx| settings_watch::open_settings_file(cx)),
            );

        let settings = cx.global::<Settings>().0.clone();
        let state = pages::PageState {
            open_dropdown: self.open_dropdown,
            fonts: self.fonts.clone(),
            shells: self.shells.clone(),
            custom_themes: self.custom_themes.clone(),
        };
        let (title, description, cards) = if searching {
            let cards = pages::search_results(&query, &settings, &state, window, cx);
            let title = if cards.is_empty() {
                "No settings match"
            } else {
                "Search results"
            };
            (title, "", cards)
        } else {
            let section = self.section;
            (
                section.title(),
                section.description(),
                pages::page(section, &settings, &state, window, cx),
            )
        };

        let right = div()
            .id("settings-page")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .child(
                div()
                    .max_w(px(760.))
                    .w_full()
                    .px(px(32.))
                    .py(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .children(pages::banner(cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::text::primary()))
                                    .child(title),
                            )
                            .child(div().text_color(rgb(theme::text::muted())).child(description)),
                    )
                    .children(cards),
            );

        div()
            .id("settings-screen")
            .debug_selector(|| "settings-screen".to_owned())
            .key_context(SETTINGS_KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::close))
            .size_full()
            .relative()
            .flex()
            .bg(rgb(theme::bg::app()))
            .child(left)
            .child(right)
            .when_some(self.toast.clone(), |root, toast| {
                root.child(
                    div()
                        .id("settings-toast")
                        .debug_selector(|| "settings-toast".to_owned())
                        .absolute()
                        .bottom(px(16.))
                        .right(px(16.))
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(theme::radius::BUTTON + 2.))
                        .bg(rgb(theme::bg::popover()))
                        .border_1()
                        .border_color(rgb(theme::border::popover()))
                        .shadow_lg()
                        .text_color(rgb(theme::text::primary()))
                        .child(toast),
                )
            })
    }
}

pub(crate) fn matches_query(d: &SettingDescriptor, folded_query: &str) -> bool {
    if folded_query.is_empty() {
        return true;
    }
    [d.label, d.description, d.keywords]
        .iter()
        .any(|text| crate::fuzzy::fold(text).contains(folded_query))
}
