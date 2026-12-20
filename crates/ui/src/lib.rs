//! GPUI views: the workspace window, title bar, sidebar, status bar and terminal panels.

pub mod appearance;
pub mod assets;
pub mod bench;
mod box_drawing;
mod count_badge;
pub mod diagnostics;
pub mod editor;
mod fuzzy;
mod group_menu;
mod hover_card;
pub mod import_export;
pub mod keymap;
mod macos;
pub mod menus;
pub mod notify;
mod palette;
mod rail;
pub mod settings;
pub mod settings_ui;
pub mod settings_watch;
mod sidebar;
mod status_bar;
pub mod store;
mod tab_area;
mod tab_menu;
mod tab_strip;
mod terminal_element;
pub mod terminal_session;
pub mod terminal_view;
pub mod text_field;
mod title_bar;
mod tooltip;
pub mod updates;
pub mod windows;
pub mod workspace;
mod workspace_groups;

#[cfg(test)]
mod ui_tests;

gpui::actions!(
    terminal,
    [
        /// Copy the selection to the clipboard.
        Copy,
        /// Paste the clipboard into the shell.
        Paste,
        /// Scroll the scrollback up one page.
        ScrollPageUp,
        /// Scroll the scrollback down one page.
        ScrollPageDown,
    ]
);

gpui::actions!(
    app,
    [
        /// Quit the application (asks first if a tab is running a program).
        Quit,
        /// Turn Secure Keyboard Entry on or off.
        ToggleSecureKeyboardEntry,
        /// Open settings.json in the default editor.
        OpenSettings,
        /// Show or hide the performance diagnostics overlay.
        ToggleDiagnostics,
    ]
);

gpui::actions!(
    workspace,
    [
        /// Open a new tab in the focused tab's group.
        NewTab,
        /// Close the focused tab and stop its process.
        CloseTab,
        /// Move keyboard focus to the sidebar.
        FocusSidebar,
        /// Create a group with a new tab.
        NewGroup,
        /// Collapse or expand the focused tab's group.
        ToggleGroupCollapse,
        /// Show the next hidden tab beside the focused one.
        ShowBeside,
        /// Take the focused tab off the screen (it keeps running).
        HideFocusedPanel,
        /// Focus the panel to the left.
        FocusPanelLeft,
        /// Focus the panel to the right.
        FocusPanelRight,
        /// Focus the panel above.
        FocusPanelUp,
        /// Focus the panel below.
        FocusPanelDown,
        /// Open the command palette.
        OpenPalette,
        /// Switch between the sidebar and the collapsed rail.
        ToggleSidebar,
        /// Move the focused tab to a group (opens the palette).
        MoveTabToGroup,
        /// Rename the focused tab (opens the palette).
        RenameTab,
        /// Show a chosen tab beside the focused one (opens the palette).
        ShowTabBeside,
        /// Collapse every group.
        CollapseAllGroups,
        /// Move the focused tab's group to a new window.
        MoveGroupToNewWindow,
        /// Make the terminal font bigger.
        IncreaseFontSize,
        /// Make the terminal font smaller.
        DecreaseFontSize,
        /// Go back to the default terminal font size.
        ResetFontSize,
        /// Jump to tab 1 in the sidebar.
        JumpToTab1,
        /// Jump to tab 2 in the sidebar.
        JumpToTab2,
        /// Jump to tab 3 in the sidebar.
        JumpToTab3,
        /// Jump to tab 4 in the sidebar.
        JumpToTab4,
        /// Jump to tab 5 in the sidebar.
        JumpToTab5,
        /// Jump to tab 6 in the sidebar.
        JumpToTab6,
        /// Jump to tab 7 in the sidebar.
        JumpToTab7,
        /// Jump to tab 8 in the sidebar.
        JumpToTab8,
        /// Jump to tab 9 in the sidebar.
        JumpToTab9,
    ]
);

gpui::actions!(
    sidebar,
    [
        /// Highlight the previous tab.
        SidebarPrevious,
        /// Highlight the next tab.
        SidebarNext,
        /// Open the highlighted tab.
        SidebarConfirm,
        /// Return focus to the terminal.
        SidebarCancel,
        /// Expand the group under the cursor.
        SidebarExpand,
        /// Collapse the group under the cursor.
        SidebarCollapse,
    ]
);

gpui::actions!(
    palette,
    [
        /// Highlight the previous result.
        SelectPrevious,
        /// Highlight the next result.
        SelectNext,
        /// Show only tabs of the next group.
        CycleGroupFilter,
        /// Close the palette.
        Dismiss,
    ]
);

/// Key context of a focused terminal, used by the keymap.
pub const TERMINAL_KEY_CONTEXT: &str = "Terminal";
/// Key context of the focused sidebar.
pub const SIDEBAR_KEY_CONTEXT: &str = "Sidebar";
/// Key context of a focused text field.
pub const TEXT_FIELD_KEY_CONTEXT: &str = "TextField";
/// Key context of the open command palette.
pub const PALETTE_KEY_CONTEXT: &str = "Palette";
