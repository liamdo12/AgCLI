//! Opening windows, moving running terminals into a new window, quitting with a
//! confirmation, and Secure Keyboard Entry.

use std::collections::HashMap;

use gpui::{
    App, AppContext as _, BorrowAppContext, Bounds, Entity, Global, PromptLevel, TaskExt as _,
    TitlebarOptions, WindowBounds, WindowOptions, point, px, size,
};
use model::{Session, TabId};

use crate::menus;
use crate::store::SessionStore;
use crate::terminal_session::TerminalSession;
use crate::workspace::Workspace;

pub const APP_NAME: &str = "AgCLI";
pub const BUNDLE_ID: &str = "dev.verticaltabterminal.app";

pub fn window_options(cx: &App) -> WindowOptions {
    let mut bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
    // Cascade new windows so they never sit exactly on top of each other.
    let open = cx.windows().len() as f32;
    bounds.origin.x += px(28. * open);
    bounds.origin.y += px(28. * open);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(APP_NAME.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(
                px(theme::size::TRAFFIC_LIGHTS_X),
                px(theme::size::TRAFFIC_LIGHTS_Y),
            )),
        }),
        window_min_size: Some(size(px(640.), px(400.))),
        app_id: Some(BUNDLE_ID.to_owned()),
        ..Default::default()
    }
}

/// Opens a window for `session`. Tabs found in `terminals` keep their running
/// terminal (moved from another window); the others start a new shell.
pub fn open_workspace_window(
    session: Session,
    terminals: HashMap<TabId, Entity<TerminalSession>>,
    cx: &mut App,
) {
    let key = cx.update_global::<SessionStore, _>(|store, _| store.add_window(session.clone()));
    let options = window_options(cx);
    cx.open_window(options, move |window, cx| {
        cx.new(|cx| Workspace::with_terminals(key, session, terminals, window, cx))
    })
    .detach_and_log_err(cx);
}

/// Every open workspace, front-most window first.
pub fn workspaces(cx: &mut App) -> Vec<Entity<Workspace>> {
    let Some(open) = cx.try_global::<OpenWorkspaces>() else {
        return Vec::new();
    };
    open.0.iter().filter_map(|w| w.upgrade()).collect()
}

/// Every workspace that exists, registered when it is created. Unlike walking the
/// windows, this also finds the workspace whose window is being updated right now.
#[derive(Default)]
pub struct OpenWorkspaces(Vec<gpui::WeakEntity<Workspace>>);

impl gpui::Global for OpenWorkspaces {}

/// Called by [`Workspace`] when it is created.
pub(crate) fn register_workspace(workspace: gpui::WeakEntity<Workspace>, cx: &mut App) {
    let mut open = cx
        .try_global::<OpenWorkspaces>()
        .map(|o| o.0.clone())
        .unwrap_or_default();
    open.retain(|w| w.upgrade().is_some());
    open.push(workspace);
    cx.set_global(OpenWorkspaces(open));
}

/// ⌘Q: quits at once, or asks first if any tab is running a program.
pub fn quit(cx: &mut App) {
    let running: usize = workspaces(cx)
        .iter()
        .map(|ws| ws.read(cx).running_tab_count(cx))
        .sum();
    let window = cx.active_window().or_else(|| cx.windows().into_iter().next());
    let (true, Some(window)) = (running > 0, window) else {
        cx.quit();
        return;
    };
    let detail = if running == 1 {
        "1 tab is running a program. Quitting stops it.".to_owned()
    } else {
        format!("{running} tabs are running programs. Quitting stops them.")
    };
    let answer = window.update(cx, |_, window, cx| {
        window.prompt(
            PromptLevel::Warning,
            &format!("Quit {APP_NAME}?"),
            Some(&detail),
            &["Quit", "Cancel"],
            cx,
        )
    });
    if let Ok(answer) = answer {
        cx.spawn(async move |cx| {
            if answer.await == Ok(0) {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    }
}

/// Whether Secure Keyboard Entry is on (shown as a check mark in the app menu).
#[derive(Default)]
pub struct SecureInput(pub bool);

impl Global for SecureInput {}

/// The menu item: flips the saved setting (Settings › Keyboard), which then applies it.
/// If settings.json can't be written right now, it still turns on or off for this run.
pub fn toggle_secure_keyboard_entry(cx: &mut App) {
    let on = !cx.try_global::<SecureInput>().is_some_and(|s| s.0);
    if crate::settings_watch::update(cx, |s| s.keyboard.secure_keyboard_entry = on).is_err() {
        set_secure_input(on, cx);
    }
}

/// Makes Secure Keyboard Entry match the settings (called whenever settings change).
pub fn apply_secure_keyboard_entry(cx: &mut App) {
    let wanted = cx
        .try_global::<crate::settings::Settings>()
        .is_some_and(|s| s.keyboard.secure_keyboard_entry);
    if wanted != cx.try_global::<SecureInput>().is_some_and(|s| s.0) {
        set_secure_input(wanted, cx);
    }
}

fn set_secure_input(on: bool, cx: &mut App) {
    crate::macos::set_secure_keyboard_entry(on);
    cx.set_global(SecureInput(on));
    cx.set_menus(menus::app_menus(cx));
}

/// Turns Secure Keyboard Entry off (on quit), so other apps are not left blocked.
pub fn release_secure_keyboard_entry(cx: &mut App) {
    if cx.try_global::<SecureInput>().is_some_and(|s| s.0) {
        crate::macos::set_secure_keyboard_entry(false);
        cx.set_global(SecureInput(false));
    }
}
