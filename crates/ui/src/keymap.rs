//! Default key bindings, shared by the app and the headless UI tests.

use gpui::KeyBinding;

use crate::text_field;
use crate::{
    CloseTab, Copy, FocusPanelDown, FocusPanelLeft, FocusPanelRight, FocusPanelUp, FocusSidebar,
    HideFocusedPanel, NewTab, Paste, SIDEBAR_KEY_CONTEXT, ScrollPageDown, ScrollPageUp, ShowBeside,
    SidebarCancel, SidebarCollapse, SidebarConfirm, SidebarExpand, SidebarNext, SidebarPrevious,
    TERMINAL_KEY_CONTEXT, TEXT_FIELD_KEY_CONTEXT, ToggleGroupCollapse,
};

pub fn default_bindings() -> Vec<KeyBinding> {
    let terminal = Some(TERMINAL_KEY_CONTEXT);
    let sidebar = Some(SIDEBAR_KEY_CONTEXT);
    let field = Some(TEXT_FIELD_KEY_CONTEXT);
    vec![
        KeyBinding::new("cmd-t", NewTab, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-d", ShowBeside, None),
        KeyBinding::new("cmd-shift-w", HideFocusedPanel, None),
        KeyBinding::new("cmd-alt-left", FocusPanelLeft, None),
        KeyBinding::new("cmd-alt-right", FocusPanelRight, None),
        KeyBinding::new("cmd-alt-up", FocusPanelUp, None),
        KeyBinding::new("cmd-alt-down", FocusPanelDown, None),
        KeyBinding::new("cmd-shift-e", FocusSidebar, None),
        KeyBinding::new("cmd-shift-[", ToggleGroupCollapse, None),
        KeyBinding::new("cmd-{", ToggleGroupCollapse, None),
        KeyBinding::new("cmd-c", Copy, terminal),
        KeyBinding::new("cmd-v", Paste, terminal),
        KeyBinding::new("shift-pageup", ScrollPageUp, terminal),
        KeyBinding::new("shift-pagedown", ScrollPageDown, terminal),
        KeyBinding::new("up", SidebarPrevious, sidebar),
        KeyBinding::new("down", SidebarNext, sidebar),
        KeyBinding::new("enter", SidebarConfirm, sidebar),
        KeyBinding::new("escape", SidebarCancel, sidebar),
        KeyBinding::new("right", SidebarExpand, sidebar),
        KeyBinding::new("left", SidebarCollapse, sidebar),
        KeyBinding::new("backspace", text_field::Backspace, field),
        KeyBinding::new("delete", text_field::Delete, field),
        KeyBinding::new("left", text_field::Left, field),
        KeyBinding::new("right", text_field::Right, field),
        KeyBinding::new("home", text_field::Home, field),
        KeyBinding::new("end", text_field::End, field),
        KeyBinding::new("cmd-left", text_field::Home, field),
        KeyBinding::new("cmd-right", text_field::End, field),
        KeyBinding::new("cmd-a", text_field::SelectAll, field),
        KeyBinding::new("cmd-v", text_field::PasteText, field),
        KeyBinding::new("enter", text_field::Confirm, field),
        KeyBinding::new("escape", text_field::Cancel, field),
    ]
}
