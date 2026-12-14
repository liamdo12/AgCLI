//! The native menu bar. Every item dispatches the same action as its shortcut, so
//! macOS shows the shortcut next to it.

use gpui::{App, Menu, MenuItem, SystemMenuType};

use crate::windows::{APP_NAME, SecureInput};
use crate::{
    CloseTab, CollapseAllGroups, Copy, DecreaseFontSize, FocusPanelDown, FocusPanelLeft, FocusPanelRight,
    FocusPanelUp, FocusSidebar, HideFocusedPanel, IncreaseFontSize, MoveGroupToNewWindow, MoveTabToGroup,
    NewGroup, NewTab, OpenPalette, OpenSettings, Paste, Quit, RenameTab, ResetFontSize, ShowBeside,
    ShowTabBeside, ToggleGroupCollapse, ToggleSecureKeyboardEntry, ToggleSidebar,
};

fn checked(name: &str, action: impl gpui::Action, on: bool) -> MenuItem {
    MenuItem::Action {
        name: name.to_owned().into(),
        action: Box::new(action),
        os_action: None,
        checked: on,
        disabled: false,
    }
}

pub fn app_menus(cx: &App) -> Vec<Menu> {
    let secure = cx.try_global::<SecureInput>().is_some_and(|s| s.0);
    vec![
        Menu {
            name: APP_NAME.into(),
            items: vec![
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::separator(),
                checked("Secure Keyboard Entry", ToggleSecureKeyboardEntry, secure),
                MenuItem::separator(),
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
                MenuItem::action("Rename Tab…", RenameTab),
                MenuItem::action("Move Tab to Group…", MoveTabToGroup),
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
                MenuItem::action("Command Palette…", OpenPalette),
                MenuItem::action("Toggle Sidebar", ToggleSidebar),
                MenuItem::separator(),
                MenuItem::action("Show a Tab Beside", ShowBeside),
                MenuItem::action("Show a Chosen Tab Beside…", ShowTabBeside),
                MenuItem::action("Hide Focused Tab from Screen", HideFocusedPanel),
                MenuItem::separator(),
                MenuItem::action("Focus Panel on the Left", FocusPanelLeft),
                MenuItem::action("Focus Panel on the Right", FocusPanelRight),
                MenuItem::action("Focus Panel Above", FocusPanelUp),
                MenuItem::action("Focus Panel Below", FocusPanelDown),
                MenuItem::separator(),
                MenuItem::action("Focus Sidebar", FocusSidebar),
                MenuItem::action("Collapse/Expand Group", ToggleGroupCollapse),
                MenuItem::action("Collapse All Groups", CollapseAllGroups),
                MenuItem::separator(),
                MenuItem::action("Bigger", IncreaseFontSize),
                MenuItem::action("Smaller", DecreaseFontSize),
                MenuItem::action("Actual Size", ResetFontSize),
                MenuItem::separator(),
                MenuItem::action("Performance Diagnostics", crate::ToggleDiagnostics),
            ],
            disabled: false,
        },
        Menu {
            name: "Window".into(),
            items: vec![MenuItem::action("Move Group to New Window", MoveGroupToNewWindow)],
            disabled: false,
        },
        Menu {
            name: "Help".into(),
            items: vec![MenuItem::action("All Commands…", OpenPalette)],
            disabled: false,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap;

    #[gpui::test]
    fn menu_bar_has_the_spec_menus_and_every_item_is_a_bound_or_menu_only_action(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let menus = app_menus(cx);
            let names: Vec<_> = menus.iter().map(|m| m.name.to_string()).collect();
            assert_eq!(names, [APP_NAME, "Shell", "Edit", "View", "Window", "Help"]);
            let bound: Vec<String> = keymap::parse(keymap::DEFAULT_KEYMAP)
                .unwrap()
                .into_iter()
                .filter_map(|e| e.action)
                .collect();
            // Items that are reached only from the menu or the palette, by design.
            let menu_only = [
                "app::ToggleSecureKeyboardEntry",
                "workspace::NewGroup",
                "workspace::RenameTab",
                "workspace::ShowTabBeside",
                "workspace::CollapseAllGroups",
                "workspace::MoveGroupToNewWindow",
            ];
            for menu in &menus {
                for item in &menu.items {
                    if let MenuItem::Action { action, name, .. } = item {
                        let action_name = action.name().to_owned();
                        assert!(
                            bound.contains(&action_name) || menu_only.contains(&action_name.as_str()),
                            "menu item {name} ({action_name}) has no shortcut"
                        );
                    }
                }
            }
        });
    }
}
