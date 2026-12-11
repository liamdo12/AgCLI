//! Vertical Tab Terminal: application entry point (fonts, keymap, menus, windows).

use std::borrow::Cow;
use std::collections::HashMap;

use gpui::App;
use ui::assets::Assets;
use ui::settings::Settings;
use ui::store::{SessionStore, data_dir, home_dir};
use ui::terminal_session::IntegrationDir;
use ui::{Quit, ToggleSecureKeyboardEntry, keymap, menus, notify, windows};

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    gpui_platform::application()
        .with_assets(Assets)
        .run(|cx: &mut App| {
            if let Err(error) = load_fonts(cx) {
                tracing::error!(%error, "failed to load bundled fonts");
            }
            cx.set_global(Settings::default());
            let data = data_dir();
            let (store, sessions) = SessionStore::load(data.clone(), home_dir());
            cx.set_global(store);
            // Shell integration scripts live next to the session; shells start without
            // integration if they cannot be written.
            let integration = data.join("shell-integration");
            let installed = match term::integration::install(&integration) {
                Ok(()) => Some(integration),
                Err(error) => {
                    tracing::warn!(%error, "shell integration not installed");
                    None
                }
            };
            cx.set_global(IntegrationDir(installed));
            cx.on_system_notification_response(notify::handle_response);

            let bindings = keymap::load(Some(&data), cx);
            cx.bind_keys(bindings);
            cx.on_action(|_: &Quit, cx| windows::quit(cx));
            cx.on_action(|_: &ToggleSecureKeyboardEntry, cx| windows::toggle_secure_keyboard_entry(cx));
            cx.on_app_quit(|cx| {
                windows::release_secure_keyboard_entry(cx);
                SessionStore::save_for_quit(cx);
                async {}
            })
            .detach();
            cx.set_menus(menus::app_menus(cx));
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            for session in sessions {
                windows::open_workspace_window(session, HashMap::new(), cx);
            }
            cx.activate(true);
        });
}

fn load_fonts(cx: &App) -> anyhow::Result<()> {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!(
            "../../../assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../assets/fonts/jetbrains-mono/JetBrainsMono-Bold.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../assets/fonts/jetbrains-mono/JetBrainsMono-Italic.ttf"
        )),
        Cow::Borrowed(include_bytes!(
            "../../../assets/fonts/jetbrains-mono/JetBrainsMono-BoldItalic.ttf"
        )),
        Cow::Borrowed(include_bytes!("../../../assets/fonts/inter/Inter-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../../assets/fonts/inter/Inter-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../../../assets/fonts/inter/Inter-SemiBold.ttf")),
    ];
    cx.text_system().add_fonts(fonts)
}
