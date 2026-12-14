//! Every window's session, saved to `session.json` shortly after each change and on quit.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{App, BorrowAppContext, Global, Task};
use model::{IdGen, LoadSource, Session, SessionFile, load_session_file, save_session_file};

const SAVE_DEBOUNCE: Duration = Duration::from_millis(500);

/// Identifies a window's entry in the store.
pub type WindowKey = u64;

pub struct SessionStore {
    dir: PathBuf,
    windows: Vec<(WindowKey, Session)>,
    pub ids: IdGen,
    next_key: WindowKey,
    quitting: bool,
    save_task: Option<Task<()>>,
}

impl Global for SessionStore {}

impl SessionStore {
    /// Loads the saved windows from `dir`. Returns the store and the sessions to open.
    pub fn load(dir: PathBuf, default_cwd: PathBuf) -> (Self, Vec<Session>) {
        let loaded = load_session_file(&dir, default_cwd);
        match loaded.source {
            LoadSource::Primary => tracing::info!(dir = %dir.display(), "restored session"),
            LoadSource::Backup => tracing::warn!(dir = %dir.display(), "restored session from backup"),
            LoadSource::Fresh => tracing::info!(dir = %dir.display(), "starting a fresh session"),
        }
        let store = Self {
            dir,
            windows: Vec::new(),
            ids: loaded.ids,
            next_key: 1,
            quitting: false,
            save_task: None,
        };
        (store, loaded.file.windows)
    }

    /// Adds a window and returns its key.
    pub fn add_window(&mut self, session: Session) -> WindowKey {
        let key = self.next_key;
        self.next_key += 1;
        self.windows.push((key, session));
        key
    }

    /// Records a window's new state and schedules a save.
    pub fn update(cx: &mut App, key: WindowKey, session: &Session) {
        cx.update_global::<Self, _>(|store, cx| {
            if let Some(entry) = store.windows.iter_mut().find(|(k, _)| *k == key) {
                entry.1 = session.clone();
            }
            store.schedule_save(cx);
        });
    }

    /// Forgets a closed window, except the last one: closing the last window quits the
    /// app, and its tabs should come back on the next launch.
    pub fn remove_window(cx: &mut App, key: WindowKey) {
        cx.update_global::<Self, _>(|store, cx| {
            if store.quitting || store.windows.len() <= 1 {
                return;
            }
            store.windows.retain(|(k, _)| *k != key);
            store.schedule_save(cx);
        });
    }

    /// Saves immediately and ignores window removals from now on (used on quit).
    pub fn save_for_quit(cx: &mut App) {
        cx.update_global::<Self, _>(|store, _| {
            store.quitting = true;
            store.save_task = None;
            store.save_now();
        });
    }

    fn schedule_save(&mut self, cx: &mut App) {
        if self.quitting {
            return;
        }
        self.save_task = Some(cx.spawn(async move |cx| {
            cx.background_executor().timer(SAVE_DEBOUNCE).await;
            cx.update(|cx| cx.update_global::<Self, _>(|store, _| store.save_now()));
        }));
    }

    fn save_now(&self) {
        let file = SessionFile::new(self.windows.iter().map(|(_, s)| s.clone()).collect());
        if let Err(error) = save_session_file(&self.dir, &file) {
            tracing::error!(%error, dir = %self.dir.display(), "failed to save session");
        }
    }
}

/// `~/Library/Application Support/VerticalTabTerminal`, or `$VTT_DATA_DIR` if set
/// (useful for testing without touching the real session).
pub fn data_dir() -> PathBuf {
    // Unit tests never read or write the real data folder.
    #[cfg(test)]
    {
        static TEST_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        return TEST_DIR
            .get_or_init(|| {
                let dir = std::env::temp_dir().join(format!("agcli-ui-tests-{}", std::process::id()));
                let _ = std::fs::create_dir_all(&dir);
                dir
            })
            .clone();
    }
    #[allow(unreachable_code)]
    if let Some(dir) = std::env::var_os("VTT_DATA_DIR") {
        return PathBuf::from(dir);
    }
    directories::BaseDirs::new()
        .map(|d| d.data_dir().join("VerticalTabTerminal"))
        .unwrap_or_else(|| std::env::temp_dir().join("VerticalTabTerminal"))
}

/// Where new sessions start: the home folder.
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}
