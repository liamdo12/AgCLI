//! Settings › Advanced › "Back up and move settings": the Export and Import panels and
//! "Undo last import".

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use gpui::{
    AnyElement, Context, Entity, FontWeight, IntoElement, ParentElement, PathPromptOptions, SharedString,
    Styled, Window, div, prelude::*, px, rgb,
};
use model::vttconfig::{self, Mode, Parsed, SectionId, SectionPlan};

use super::SettingsScreen;
use super::controls::text_button;
use crate::import_export;
use crate::text_field::TextField;

pub enum Transfer {
    Export {
        selected: BTreeSet<SectionId>,
        sizes: BTreeMap<SectionId, Option<usize>>,
        machine: Entity<TextField>,
    },
    Import {
        path: PathBuf,
        parsed: Box<Parsed>,
        mode: Mode,
        selected: BTreeSet<SectionId>,
        expanded: BTreeSet<SectionId>,
    },
    Failed {
        message: String,
    },
}

fn size_text(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} bytes")
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl SettingsScreen {
    fn window_session(&self, cx: &gpui::App) -> Option<model::Session> {
        self.workspace
            .as_ref()?
            .upgrade()
            .map(|ws| ws.read(cx).session().clone())
    }

    pub(crate) fn start_export(&mut self, cx: &mut Context<Self>) {
        let layout = self.window_session(cx);
        let snapshot = import_export::snapshot(cx, layout.as_ref());
        let sizes: BTreeMap<SectionId, Option<usize>> = SectionId::ALL
            .into_iter()
            .map(|id| (id, vttconfig::section_size(&snapshot, id)))
            .collect();
        let selected = SectionId::ALL
            .into_iter()
            .filter(|id| id.default_on() && sizes[id].is_some())
            .collect();
        let machine = cx.new(|cx| TextField::new("", "Optional label, e.g. Work laptop", cx));
        self.transfer = Some(Transfer::Export {
            selected,
            sizes,
            machine,
        });
        cx.notify();
    }

    fn finish_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Transfer::Export {
            selected, machine, ..
        }) = &self.transfer
        else {
            return;
        };
        let sections: Vec<SectionId> = selected.iter().copied().collect();
        let machine = machine.read(cx).text().to_owned();
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let answer = cx.prompt_for_new_path(&home, Some(&import_export::default_file_name()));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = answer.await else { return };
            let _ = this.update(cx, |s, cx| {
                let layout = s.window_session(cx);
                let snapshot = import_export::snapshot(cx, layout.as_ref());
                let message = match import_export::export_to(&path, &snapshot, &sections, &machine) {
                    Ok(removed) if removed.is_empty() => {
                        format!("Exported {} sections to {}", sections.len(), file_name(&path))
                    }
                    Ok(removed) => format!(
                        "Exported {} sections to {} (left out {} value(s) that looked like keys or tokens)",
                        sections.len(),
                        file_name(&path),
                        removed.len()
                    ),
                    Err(error) => format!("Could not export: {error}"),
                };
                s.transfer = None;
                s.show_toast(message, cx);
            });
        })
        .detach();
    }

    pub(crate) fn choose_import_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |s, cx| s.open_import(path, cx));
            }
        })
        .detach();
    }

    /// Reads and validates a file, then shows what importing it would change.
    pub fn open_import(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.section = model::settings::Section::Advanced;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let parsed = std::fs::read_to_string(&path)
            .map_err(|e| format!("Could not read {}: {e}", file_name(&path)))
            .and_then(|text| vttconfig::parse(&text, home.as_deref()));
        self.transfer = Some(match parsed {
            Ok(parsed) => {
                let current = import_export::snapshot(cx, None);
                let plans = vttconfig::plan(&current, &parsed, Mode::Merge, &import_export::default_keymap());
                let selected = plans
                    .iter()
                    .filter(|(_, p)| !p.changes.is_empty())
                    .map(|(id, _)| *id)
                    .collect();
                Transfer::Import {
                    path,
                    parsed: Box::new(parsed),
                    mode: Mode::Merge,
                    selected,
                    expanded: BTreeSet::new(),
                }
            }
            Err(message) => Transfer::Failed { message },
        });
        cx.notify();
    }

    fn finish_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Transfer::Import {
            path,
            parsed,
            mode,
            selected,
            ..
        }) = &self.transfer
        else {
            return;
        };
        let (path, parsed, mode) = (path.clone(), parsed.clone(), *mode);
        let selected: Vec<SectionId> = selected.iter().copied().collect();
        let data = crate::store::data_dir();
        let before = import_export::snapshot(cx, None);
        // Everything is checked in memory first: a bad file changes nothing.
        let next = match vttconfig::apply(&before, &parsed, mode, &selected) {
            Ok(next) => next,
            Err(error) => {
                self.transfer = Some(Transfer::Failed {
                    message: format!("Nothing was imported: {error}"),
                });
                cx.notify();
                return;
            }
        };
        let settings = import_export::settings_file(cx);
        let result = import_export::backup(&data, &settings)
            .and_then(|_| import_export::write_state(&data, &next, &before, cx));
        if let Err(error) = result {
            // Put back whatever was written before the error.
            if let Some(backup) = import_export::last_backup(&data) {
                let _ = import_export::restore(&data, &settings, &backup);
                import_export::reload_after_restore(&data, cx);
            }
            self.transfer = Some(Transfer::Failed {
                message: format!("Nothing was imported: {error}"),
            });
            cx.notify();
            return;
        }
        self.user_keymap = crate::keymap::user_entries(&data);
        self.custom_themes = crate::appearance::custom_themes(&data);
        if selected.contains(&SectionId::Layout)
            && let Some(layout) = next
                .layout
                .as_ref()
                .and_then(|v| serde_json::from_value::<model::Session>(v.clone()).ok())
        {
            let session = cx.update_global::<crate::store::SessionStore, _>(|store, _| {
                layout.with_new_ids(&mut store.ids)
            });
            crate::windows::open_workspace_window(session, Default::default(), cx);
        }
        let _ = window;
        self.transfer = None;
        let n = selected.len();
        self.show_toast(
            format!(
                "Imported {n} section{} from {}. Undo is in Advanced.",
                if n == 1 { "" } else { "s" },
                file_name(&path)
            ),
            cx,
        );
    }

    pub(crate) fn undo_import(&mut self, cx: &mut Context<Self>) {
        let data = crate::store::data_dir();
        let Some(backup) = import_export::last_backup(&data) else {
            return;
        };
        let settings = import_export::settings_file(cx);
        let message = match import_export::restore(&data, &settings, &backup) {
            Ok(()) => {
                import_export::reload_after_restore(&data, cx);
                self.user_keymap = crate::keymap::user_entries(&data);
                self.custom_themes = crate::appearance::custom_themes(&data);
                "The last import was undone".to_owned()
            }
            Err(error) => format!("Could not undo the import: {error}"),
        };
        self.show_toast(message, cx);
    }
}

fn checkbox(id: String, on: bool, enabled: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .size(px(16.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if on && enabled {
            theme::accent()
        } else {
            theme::border::control()
        }))
        .when(on && enabled, |d| {
            d.bg(rgb(theme::accent())).text_color(rgb(0xFFFFFF)).child("✓")
        })
        .when(enabled, |d| d.cursor_pointer())
        .text_size(px(11.))
}

fn muted(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(theme::size::UI_FONT_SMALL + 1.))
        .text_color(rgb(theme::text::muted()))
        .child(text.into())
}

/// The card's contents: the idle buttons, or the open panel.
pub fn render(screen: &SettingsScreen, cx: &mut Context<SettingsScreen>) -> AnyElement {
    let body = match &screen.transfer {
        None => idle(cx),
        Some(Transfer::Export {
            selected,
            sizes,
            machine,
        }) => export_panel(selected, sizes, machine, cx),
        Some(Transfer::Import {
            path,
            parsed,
            mode,
            selected,
            expanded,
        }) => import_panel(path, parsed, *mode, selected, expanded, cx),
        Some(Transfer::Failed { message }) => div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .debug_selector(|| "import-error".to_owned())
                    .text_color(rgb(theme::status::error_text()))
                    .child(message.clone()),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        text_button("import-choose-again", "Choose another file", false)
                            .on_click(cx.listener(|s, _, window, cx| s.choose_import_file(window, cx))),
                    )
                    .child(
                        text_button("transfer-cancel", "Close", false).on_click(cx.listener(
                            |s, _, _, cx| {
                                s.transfer = None;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .into_any_element(),
    };
    div().p(px(16.)).child(body).into_any_element()
}

fn idle(cx: &mut Context<SettingsScreen>) -> AnyElement {
    let can_undo = import_export::last_backup(&crate::store::data_dir()).is_some();
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(muted(
            "Save your settings to a .vttconfig file, or bring them in from one.",
        ))
        .child(
            div()
                .flex()
                .gap(px(8.))
                .child(
                    text_button("export-open", "Export…", false)
                        .on_click(cx.listener(|s, _, _, cx| s.start_export(cx))),
                )
                .child(
                    text_button("import-open", "Import…", false)
                        .on_click(cx.listener(|s, _, window, cx| s.choose_import_file(window, cx))),
                )
                .when(can_undo, |d| {
                    d.child(
                        text_button("import-undo", "Undo last import", false)
                            .on_click(cx.listener(|s, _, _, cx| s.undo_import(cx))),
                    )
                }),
        )
        .into_any_element()
}

fn export_panel(
    selected: &BTreeSet<SectionId>,
    sizes: &BTreeMap<SectionId, Option<usize>>,
    machine: &Entity<TextField>,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let rows = SectionId::ALL.into_iter().map(|id| {
        let size = sizes.get(&id).copied().flatten();
        let enabled = size.is_some();
        let on = selected.contains(&id);
        div()
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                checkbox(format!("export-{}", id.key()), on, enabled).when(enabled, |d| {
                    d.on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(Transfer::Export { selected, .. }) = &mut s.transfer
                            && !selected.remove(&id)
                        {
                            selected.insert(id);
                        }
                        cx.notify();
                    }))
                }),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_color(rgb(if enabled {
                                theme::text::primary()
                            } else {
                                theme::text::faint()
                            }))
                            .child(id.label()),
                    )
                    .child(muted(id.description())),
            )
            .child(muted(size.map_or("Nothing to export".to_owned(), size_text)))
    });
    div()
        .debug_selector(|| "export-panel".to_owned())
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text::primary())).child("Export settings"))
        .children(rows)
        .child(
            div()
                .mt(px(6.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(muted("Machine label"))
                .child(
                    div()
                        .flex_1()
                        .h(px(28.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(theme::radius::BUTTON))
                        .bg(rgb(theme::bg::input()))
                        .border_1()
                        .border_color(rgb(theme::border::control()))
                        .child(machine.clone()),
                ),
        )
        .child(muted(
            "Never included: environment variables, shell history, passwords or API keys, and files AgCLI doesn't manage. \
             Anything that looks like a key or token is left out.",
        ))
        .child(
            div()
                .mt(px(6.))
                .flex()
                .gap(px(8.))
                .child(text_button("export-save", "Export…", true).on_click(cx.listener(|s, _, window, cx| s.finish_export(window, cx))))
                .child(text_button("transfer-cancel", "Cancel", false).on_click(cx.listener(|s, _, _, cx| {
                    s.transfer = None;
                    cx.notify();
                }))),
        )
        .into_any_element()
}

fn import_panel(
    path: &std::path::Path,
    parsed: &Parsed,
    mode: Mode,
    selected: &BTreeSet<SectionId>,
    expanded: &BTreeSet<SectionId>,
    cx: &mut Context<SettingsScreen>,
) -> AnyElement {
    let current = import_export::snapshot(cx, None);
    let plans: BTreeMap<SectionId, SectionPlan> =
        vttconfig::plan(&current, parsed, mode, &import_export::default_keymap());
    let h = &parsed.header;
    let header = format!(
        "{} · exported {} · AgCLI {}{}",
        file_name(path),
        if h.exported_at.is_empty() {
            "at an unknown time"
        } else {
            &h.exported_at
        },
        if h.app_version.is_empty() {
            "?"
        } else {
            &h.app_version
        },
        if h.machine.is_empty() {
            String::new()
        } else {
            format!(" · {}", h.machine)
        },
    );
    let mode_button = |label: &'static str, value: Mode| {
        let on = mode == value;
        div()
            .id(SharedString::from(format!("import-mode-{label}")))
            .debug_selector(move || format!("import-mode-{label}"))
            .px(px(10.))
            .h(px(24.))
            .flex()
            .items_center()
            .rounded(px(theme::radius::BUTTON))
            .text_color(rgb(if on {
                theme::text::primary()
            } else {
                theme::text::muted()
            }))
            .when(on, |d| d.bg(rgb(theme::selection::focused_tab())))
            .cursor_pointer()
            .on_click(cx.listener(move |s, _, _, cx| {
                if let Some(Transfer::Import { mode, .. }) = &mut s.transfer {
                    *mode = value;
                }
                cx.notify();
            }))
            .child(label)
    };
    let rows = plans.iter().map(|(&id, plan)| {
        let has_changes = !plan.changes.is_empty();
        let on = has_changes && selected.contains(&id);
        let open = expanded.contains(&id);
        div()
            .py(px(6.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        checkbox(format!("import-{}", id.key()), on, has_changes).when(has_changes, |d| {
                            d.on_click(cx.listener(move |s, _, _, cx| {
                                if let Some(Transfer::Import { selected, .. }) = &mut s.transfer
                                    && !selected.remove(&id)
                                {
                                    selected.insert(id);
                                }
                                cx.notify();
                            }))
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_color(rgb(theme::text::primary()))
                            .child(id.label()),
                    )
                    .child(muted(plan.summary()))
                    .when(has_changes, |d| {
                        d.child(
                            div()
                                .id(SharedString::from(format!("import-expand-{}", id.key())))
                                .debug_selector(move || format!("import-expand-{}", id.key()))
                                .px(px(6.))
                                .cursor_pointer()
                                .text_color(rgb(theme::text::muted()))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    if let Some(Transfer::Import { expanded, .. }) = &mut s.transfer
                                        && !expanded.remove(&id)
                                    {
                                        expanded.insert(id);
                                    }
                                    cx.notify();
                                }))
                                .child(if open { "▾" } else { "▸" }),
                        )
                    }),
            )
            .when(open, |d| {
                d.child(
                    div()
                        .debug_selector(move || format!("import-changes-{}", id.key()))
                        .pl(px(26.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children(
                            plan.changes
                                .iter()
                                .map(|c| muted(format!("{}: {} → {}", c.label, c.old, c.new))),
                        ),
                )
            })
            .children(plan.conflicts.iter().map(|c| {
                div()
                    .pl(px(26.))
                    .text_size(px(theme::size::UI_FONT_SMALL + 1.))
                    .text_color(rgb(theme::status::bell()))
                    .child(format!("⚠ {c}"))
            }))
            .when(!plan.unknown_keys.is_empty(), |d| {
                d.child(div().pl(px(26.)).child(muted(format!(
                    "From a newer version, skipped: {}",
                    plan.unknown_keys.join(", ")
                ))))
            })
    });
    let any_selected = plans
        .iter()
        .any(|(id, p)| !p.changes.is_empty() && selected.contains(id));
    div()
        .debug_selector(|| "import-panel".to_owned())
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text::primary()))
                .child("Import settings"),
        )
        .child(muted(header))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(mode_button("Merge", Mode::Merge))
                .child(mode_button("Replace", Mode::Replace))
                .child(muted(match mode {
                    Mode::Merge => "Changes only the values that differ; everything else stays.",
                    Mode::Replace => {
                        "Checked sections become the file's; the rest of them go back to defaults."
                    }
                })),
        )
        .children(rows)
        .when(!parsed.unknown_sections.is_empty(), |d| {
            d.child(muted(format!(
                "Sections from a newer version, skipped: {}",
                parsed.unknown_sections.join(", ")
            )))
        })
        .child(muted(
            "Your current settings are backed up first; you can undo the import afterwards.",
        ))
        .child(
            div()
                .mt(px(6.))
                .flex()
                .gap(px(8.))
                .child(
                    text_button("import-apply", "Import", true).when(any_selected, |d| {
                        d.on_click(cx.listener(|s, _, window, cx| s.finish_import(window, cx)))
                    }),
                )
                .child(
                    text_button("import-choose-again", "Choose another file", false)
                        .on_click(cx.listener(|s, _, window, cx| s.choose_import_file(window, cx))),
                )
                .child(
                    text_button("transfer-cancel", "Cancel", false).on_click(cx.listener(|s, _, _, cx| {
                        s.transfer = None;
                        cx.notify();
                    })),
                ),
        )
        .into_any_element()
}
