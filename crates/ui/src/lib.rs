//! GPUI views: the workspace window, title bar, sidebar, status bar and terminal panels.

pub mod assets;
mod box_drawing;
mod group_menu;
pub mod keymap;
pub mod settings;
mod sidebar;
mod status_bar;
pub mod store;
mod tab_area;
mod terminal_element;
pub mod terminal_session;
pub mod terminal_view;
pub mod text_field;
mod title_bar;
mod tooltip;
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

/// Key context of a focused terminal, used by the keymap.
pub const TERMINAL_KEY_CONTEXT: &str = "Terminal";
/// Key context of the focused sidebar.
pub const SIDEBAR_KEY_CONTEXT: &str = "Sidebar";
/// Key context of a focused text field.
pub const TEXT_FIELD_KEY_CONTEXT: &str = "TextField";
