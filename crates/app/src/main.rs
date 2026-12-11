//! Vertical Tab Terminal: application entry point (windows, fonts, keymap, menus).

use std::borrow::Cow;

use gpui::{
    App, BorrowAppContext, Bounds, KeyBinding, Menu, MenuItem, SystemMenuType, TitlebarOptions, WindowBounds,
    WindowOptions, point, prelude::*, px, size,
};
use model::Session;
use ui::assets::Assets;
use ui::settings::Settings;
use ui::store::{SessionStore, data_dir, home_dir};
use ui::workspace::Workspace;
use ui::{
    CloseTab, Copy, FocusPanelDown, FocusPanelLeft, FocusPanelRight, FocusPanelUp, FocusSidebar,
    HideFocusedPanel, NewGroup, NewTab, Paste, ShowBeside, ToggleGroupCollapse,
};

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

    gpui_platform::application()
        .with_assets(Assets)
        .run(|cx: &mut App| {
            if let Err(error) = load_fonts(cx) {
                tracing::error!(%error, "failed to load bundled fonts");
            }
            cx.set_global(Settings::default());
            let (store, windows) = SessionStore::load(data_dir(), home_dir());
            cx.set_global(store);

            bind_keys(cx);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.on_app_quit(|cx| {
                SessionStore::save_for_quit(cx);
                async {}
            })
            .detach();
            set_menus(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            for session in windows {
                open_window(session, cx);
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

fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    cx.bind_keys(ui::keymap::default_bindings());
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
            name: "Shell".into(),
            items: vec![
                MenuItem::action("New Tab", NewTab),
                MenuItem::action("New Group", NewGroup),
                MenuItem::separator(),
                MenuItem::action("Close Tab", CloseTab),
            ],
            disabled: false,
        },
        Menu {
            name: "Edit".into(),
            items: vec![MenuItem::action("Copy", Copy), MenuItem::action("Paste", Paste)],
            disabled: false,
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action("Show a Tab Beside", ShowBeside),
                MenuItem::action("Hide Focused Tab from Screen", HideFocusedPanel),
                MenuItem::separator(),
                MenuItem::action("Focus Panel on the Left", FocusPanelLeft),
                MenuItem::action("Focus Panel on the Right", FocusPanelRight),
                MenuItem::action("Focus Panel Above", FocusPanelUp),
                MenuItem::action("Focus Panel Below", FocusPanelDown),
                MenuItem::separator(),
                MenuItem::action("Focus Sidebar", FocusSidebar),
                MenuItem::action("Collapse/Expand Group", ToggleGroupCollapse),
            ],
            disabled: false,
        },
    ]);
}

fn open_window(session: Session, cx: &mut App) {
    let key = cx.update_global::<SessionStore, _>(|store, _| store.add_window(session.clone()));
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
    cx.open_window(options, move |window, cx| {
        cx.new(|cx| Workspace::new(key, session, window, cx))
    })
    .detach_and_log_err(cx);
}
