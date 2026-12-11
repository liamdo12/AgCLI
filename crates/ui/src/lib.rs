//! GPUI views: the workspace window, title bar, sidebar, status bar and terminal panels.

pub mod assets;
mod box_drawing;
pub mod settings;
mod sidebar;
mod status_bar;
pub mod store;
mod terminal_element;
pub mod terminal_session;
pub mod terminal_view;
mod title_bar;
pub mod workspace;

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
    ]
);

/// Key context of a focused terminal, used by the keymap.
pub const TERMINAL_KEY_CONTEXT: &str = "Terminal";
/// Key context of the focused sidebar.
pub const SIDEBAR_KEY_CONTEXT: &str = "Sidebar";
