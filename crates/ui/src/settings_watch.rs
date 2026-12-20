//! Loads `settings.json`, migrates older files (keeping a backup), watches the file and
//! applies changes live, and saves changes made in the app.
//!
//! Rules that protect the user's file:
//! - a broken file is never written: the last good settings stay in effect and saving
//!   is blocked until the file parses again (or the user resets it);
//! - a file from a newer AgCLI is read but never written;
//! - writes merge into the file's JSON, so unknown keys and key order survive;
//! - our own writes are recognised by their bytes, so they don't count as edits.

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use gpui::{App, BorrowAppContext, Global, Task};
use model::settings::{self as m, LoadedSettings};
use notify::Watcher;

use crate::settings::{Problem, Settings, SettingsFile, SettingsProblem, settings_path};
use crate::windows::workspaces;

/// Wait this long after a change before reloading (editors write in several steps).
const DEBOUNCE: Duration = Duration::from_millis(200);
/// Changes made in the app are written after this much quiet.
const SAVE_DELAY: Duration = Duration::from_millis(300);

/// Keeps the file watcher alive.
struct SettingsWatcher(#[allow(dead_code)] notify::RecommendedWatcher);

impl Global for SettingsWatcher {}

/// The pending debounced save.
struct PendingSave(#[allow(dead_code)] Task<()>);

impl Global for PendingSave {}

/// Loads the settings and starts watching the file. Call once at startup.
pub fn init(data_dir: &Path, cx: &mut App) {
    let path = settings_path(data_dir);
    cx.set_global(SettingsFile {
        path: path.clone(),
        document: serde_json::Value::Object(Default::default()),
        writable: false,
        last_written: None,
    });
    match m::load_settings(&path) {
        Ok(loaded) => {
            let loaded = prepare_on_disk(&path, loaded, cx);
            apply_loaded(loaded, cx);
        }
        Err(problem) => {
            tracing::warn!(%problem, "settings.json not applied");
            cx.set_global(Settings(m::Settings::new()));
            cx.set_global(SettingsProblem(Some(Problem::broken(&problem))));
        }
    }

    let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
    let watched = path.clone();
    let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event
            && event.paths.iter().any(|p| p.file_name() == watched.file_name())
        {
            let _ = tx.unbounded_send(());
        }
    });
    match watcher {
        Ok(mut watcher) => {
            if let Err(error) = watcher.watch(data_dir, notify::RecursiveMode::NonRecursive) {
                tracing::warn!(%error, "settings will not reload automatically");
            }
            cx.set_global(SettingsWatcher(watcher));
        }
        Err(error) => tracing::warn!(%error, "settings will not reload automatically"),
    }

    cx.spawn(async move |cx| {
        while rx.next().await.is_some() {
            cx.background_executor().timer(DEBOUNCE).await;
            while rx.try_recv().is_ok() {}
            let path: PathBuf = path.clone();
            cx.update(|cx| reload(&path, cx));
        }
    })
    .detach();
}

/// First load: write the defaults if there is no file, and migrate an older file to the
/// current version after copying it to `settings.json.v<N>.bak`.
fn prepare_on_disk(path: &Path, mut loaded: LoadedSettings, cx: &mut App) -> LoadedSettings {
    let needs_write = loaded.missing || loaded.migrated_from.is_some();
    if !needs_write {
        return loaded;
    }
    if let Some(from) = loaded.migrated_from {
        let backup = path.with_extension(format!("json.v{from}.bak"));
        if !backup.exists()
            && let Err(error) = std::fs::copy(path, &backup)
        {
            tracing::warn!(%error, "could not back up settings.json; leaving it unmigrated");
            return loaded;
        }
        tracing::info!(from, backup = %backup.display(), "settings.json migrated");
    }
    let document = m::merge_into(&loaded.document, &loaded.settings);
    match m::write_settings(path, &document) {
        Ok(bytes) => {
            loaded.document = document;
            cx.update_global::<SettingsFile, _>(|f, _| f.last_written = Some(bytes));
        }
        Err(error) => tracing::warn!(%error, "could not write settings.json"),
    }
    loaded
}

/// The file changed on disk.
pub(crate) fn reload(path: &Path, cx: &mut App) {
    if let Ok(bytes) = std::fs::read(path)
        && cx
            .try_global::<SettingsFile>()
            .is_some_and(|f| f.last_written.as_deref() == Some(bytes.as_slice()))
    {
        return;
    }
    match m::load_settings(path) {
        // Nothing changed since we last loaded or wrote it (a late or duplicate
        // watcher event): don't undo changes made in the app since then.
        Ok(loaded)
            if cx
                .try_global::<SettingsFile>()
                .is_some_and(|f| f.writable && f.document == loaded.document) => {}
        Ok(loaded) => apply_loaded(loaded, cx),
        Err(problem) => {
            tracing::warn!(%problem, "settings.json not applied");
            cx.update_global::<SettingsFile, _>(|f, _| f.writable = false);
            cx.set_global(SettingsProblem(Some(Problem::broken(&problem))));
            cx.refresh_windows();
        }
    }
}

/// Puts freshly loaded settings into effect.
pub fn apply_loaded(loaded: LoadedSettings, cx: &mut App) {
    tracing::info!("settings loaded");
    let problem = if !loaded.writable {
        Some(Problem::newer_version())
    } else if !loaded.unknown_keys.is_empty() {
        Some(Problem::unknown_keys(&loaded.unknown_keys))
    } else {
        None
    };
    cx.update_global::<SettingsFile, _>(|f, _| {
        f.document = loaded.document.clone();
        f.writable = loaded.writable;
    });
    cx.set_global(SettingsProblem(problem));
    set_in_effect(loaded.settings, cx);
}

/// Applies settings to every window and tab at once.
fn set_in_effect(settings: m::Settings, cx: &mut App) {
    let scrollback = settings.advanced.scrollback.lines();
    let cursor = crate::terminal_session::cursor_kind(settings.appearance.cursor_shape);
    let diagnostics = settings.advanced.diagnostics;
    cx.set_global(Settings(settings));
    for ws in workspaces(cx) {
        for terminal in ws.read(cx).all_terminals() {
            terminal.read(cx).core().configure(scrollback, cursor);
        }
    }
    crate::appearance::apply(cx);
    crate::windows::apply_secure_keyboard_entry(cx);
    // The bench mode drives the probes itself.
    if !crate::diagnostics::enabled()
        || cx
            .try_global::<crate::diagnostics::DiagnosticsOverlay>()
            .is_some()
    {
        crate::diagnostics::set_overlay(diagnostics, cx);
    }
    cx.refresh_windows();
}

/// Why a change made in the app could not be saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveBlocked {
    /// The file is broken or from a newer version; it must be fixed or reset first.
    FileNotWritable,
}

/// Changes a setting from the app: applies it everywhere at once and writes the file
/// after a short quiet period. Returns how many tabs it applied to.
pub fn update(cx: &mut App, change: impl FnOnce(&mut m::Settings)) -> Result<usize, SaveBlocked> {
    let writable = cx.try_global::<SettingsFile>().is_some_and(|f| f.writable);
    if !writable {
        return Err(SaveBlocked::FileNotWritable);
    }
    let mut next = cx
        .try_global::<Settings>()
        .map(|s| s.0.clone())
        .unwrap_or_default();
    change(&mut next);
    let next = match next.validate() {
        Ok(next) => next,
        // The controls only produce valid values; keep the current settings if not.
        Err(error) => {
            tracing::warn!(%error, "rejected a settings change");
            return Ok(0);
        }
    };
    set_in_effect(next, cx);
    let task = cx.spawn(async move |cx| {
        cx.background_executor().timer(SAVE_DELAY).await;
        cx.update(save_now);
    });
    cx.set_global(PendingSave(task));
    let tabs = workspaces(cx)
        .iter()
        .map(|ws| ws.read(cx).all_terminals().len())
        .sum();
    Ok(tabs)
}

/// Writes the settings in effect into the file (merging into its JSON).
fn save_now(cx: &mut App) {
    let Some(file) = cx.try_global::<SettingsFile>().cloned() else {
        return;
    };
    if !file.writable {
        return;
    }
    let settings = cx.global::<Settings>().0.clone();
    let document = m::merge_into(&file.document, &settings);
    let path = file.path.clone();
    match m::write_settings(&path, &document) {
        Ok(bytes) => cx.update_global::<SettingsFile, _>(|f, _| {
            f.document = document;
            f.last_written = Some(bytes);
        }),
        Err(error) => tracing::warn!(%error, "could not save settings.json"),
    }
}

/// An import: writes these settings (merged into the file's JSON when it is readable, so
/// unknown keys survive) and puts them into effect.
pub fn replace_all(settings: m::Settings, cx: &mut App) -> std::io::Result<()> {
    let Some(file) = cx.try_global::<SettingsFile>().cloned() else {
        return Ok(());
    };
    let base = if file.writable {
        file.document.clone()
    } else {
        serde_json::json!({})
    };
    let document = m::merge_into(&base, &settings);
    let bytes = m::write_settings(&file.path, &document)?;
    cx.update_global::<SettingsFile, _>(|f, _| {
        f.document = document;
        f.writable = true;
        f.last_written = Some(bytes);
    });
    cx.set_global(SettingsProblem(None));
    set_in_effect(settings, cx);
    Ok(())
}

/// Re-reads settings.json even if it looks unchanged (after undoing an import).
pub fn reload_from_disk(path: &Path, cx: &mut App) {
    match m::load_settings(path) {
        Ok(loaded) => apply_loaded(loaded, cx),
        Err(problem) => {
            cx.update_global::<SettingsFile, _>(|f, _| f.writable = false);
            cx.set_global(SettingsProblem(Some(Problem::broken(&problem))));
            cx.refresh_windows();
        }
    }
}

/// Settings › Advanced › Reset, and the banner's "Reset" for a broken file: back to the
/// defaults. A broken file is first copied to `settings.json.broken.bak`.
pub fn reset_all(cx: &mut App) {
    let Some(path) = cx.try_global::<SettingsFile>().map(|f| f.path.clone()) else {
        return;
    };
    if m::load_settings(&path).is_err() && path.exists() {
        let _ = std::fs::copy(&path, path.with_extension("json.broken.bak"));
    }
    let settings = m::Settings::new();
    let document = m::merge_into(&serde_json::json!({}), &settings);
    match m::write_settings(&path, &document) {
        Ok(bytes) => cx.update_global::<SettingsFile, _>(|f, _| {
            f.document = document;
            f.writable = true;
            f.last_written = Some(bytes);
        }),
        Err(error) => tracing::warn!(%error, "could not reset settings.json"),
    }
    cx.set_global(SettingsProblem(None));
    set_in_effect(settings, cx);
}

/// ⌘, until the Settings screen exists, and "Open settings.json": opens the file in
/// the default editor (created with the defaults if missing).
pub fn open_settings_file(cx: &mut App) {
    let Some(path) = cx.try_global::<SettingsFile>().map(|f| f.path.clone()) else {
        return;
    };
    if !path.exists() {
        let document = m::merge_into(&serde_json::json!({}), &m::Settings::new());
        if let Err(error) = m::write_settings(&path, &document) {
            tracing::warn!(%error, "could not create settings.json");
            return;
        }
    }
    cx.open_with_system(&path);
}
