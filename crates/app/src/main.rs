//! Vertical Tab Terminal: application entry point (window, fonts, keymap, menus).

use std::borrow::Cow;

use gpui::{
    App, Bounds, KeyBinding, Menu, MenuItem, SystemMenuType, TitlebarOptions, WindowBounds, WindowOptions,
    point, prelude::*, px, size,
};
use ui::settings::Settings;
use ui::workspace::Workspace;
use ui::{Copy, Paste, ScrollPageDown, ScrollPageUp, TERMINAL_KEY_CONTEXT};

gpui::actions!(
    app,
    [
        /// Quit the application.
        Quit,
    ]
);

const APP_NAME: &str = "Vertical Tab Terminal";
const BUNDLE_ID: &str = "dev.verticaltabterminal.app";

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    gpui_platform::application().run(|cx: &mut App| {
        if let Err(error) = load_fonts(cx) {
            tracing::error!(%error, "failed to load bundled fonts");
        }
        cx.set_global(Settings::default());
        bind_keys(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        set_menus(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        open_main_window(cx);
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

fn bind_keys(cx: &mut App) {
    let terminal = Some(TERMINAL_KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-c", Copy, terminal),
        KeyBinding::new("cmd-v", Paste, terminal),
        KeyBinding::new("shift-pageup", ScrollPageUp, terminal),
        KeyBinding::new("shift-pagedown", ScrollPageDown, terminal),
    ]);
}

fn set_menus(cx: &mut App) {
    cx.set_menus([
        Menu {
            name: APP_NAME.into(),
            items: vec![
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action(format!("Quit {APP_NAME}"), Quit),
            ],
            disabled: false,
        },
        Menu {
            name: "Edit".into(),
            items: vec![MenuItem::action("Copy", Copy), MenuItem::action("Paste", Paste)],
            disabled: false,
        },
    ]);
}

fn open_main_window(cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
    let options = WindowOptions {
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
    };
    cx.open_window(options, |window, cx| cx.new(|cx| Workspace::new(window, cx)))
        .detach_and_log_err(cx);
}
