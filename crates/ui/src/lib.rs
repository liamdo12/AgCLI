//! GPUI views: the workspace window, title bar and terminal panels.

mod box_drawing;
pub mod settings;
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

/// Key context of a focused terminal, used by the keymap.
pub const TERMINAL_KEY_CONTEXT: &str = "Terminal";
