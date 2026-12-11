//! Loads `settings.json`, watches it, and applies changes live.

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use gpui::{App, Global};
use notify::Watcher;

use crate::settings::{Settings, SettingsFile, SettingsProblem, load, settings_path};
use crate::windows::workspaces;

/// Wait this long after a change before reloading (editors write in several steps).
const DEBOUNCE: Duration = Duration::from_millis(200);

/// Keeps the file watcher alive.
struct SettingsWatcher(#[allow(dead_code)] notify::RecommendedWatcher);

impl Global for SettingsWatcher {}

/// Creates `settings.json` with every default if it is missing.
pub fn ensure_file(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, Settings::default_file())?;
    }
    Ok(())
}

/// Loads the settings and starts watching the file. Call once at startup.
pub fn init(data_dir: &Path, cx: &mut App) {
    let path = settings_path(data_dir);
    if let Err(error) = ensure_file(&path) {
        tracing::warn!(%error, "could not create settings.json");
    }
    cx.set_global(SettingsFile(path.clone()));
    apply(load(&path), cx);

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
            cx.update(|cx| apply(load(&path), cx));
        }
    })
    .detach();
}

/// Applies freshly loaded settings, or reports why they could not be used.
pub fn apply(result: Result<Settings, String>, cx: &mut App) {
    match result {
        Ok(settings) => {
            tracing::info!("settings loaded");
            let scrollback = settings.scrollback_lines;
            cx.set_global(settings);
            cx.set_global(SettingsProblem(None));
            for ws in workspaces(cx) {
                for terminal in ws.read(cx).all_terminals() {
                    terminal.read(cx).core().set_scrollback(scrollback);
                }
            }
        }
        Err(error) => {
            tracing::warn!(%error, "settings.json not applied");
            cx.set_global(SettingsProblem(Some(error)));
        }
    }
    cx.refresh_windows();
}

/// ⌘, / ⚙: opens settings.json in the default editor.
pub fn open_settings_file(cx: &mut App) {
    let Some(path) = cx.try_global::<SettingsFile>().map(|f| f.0.clone()) else {
        return;
    };
    if let Err(error) = ensure_file(&path) {
        tracing::warn!(%error, "could not create settings.json");
        return;
    }
    cx.open_with_system(&path);
}
