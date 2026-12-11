//! Headless UI tests: a real `Workspace` (with real `/bin/sh` shells) driven by
//! simulated keystrokes, text input and mouse drags. They cover what computer use
//! cannot do in this app (typing, dragging, shortcuts).

use gpui::{
    BorrowAppContext, Entity, Modifiers, MouseButton, Point, TestAppContext, VisualTestContext, point,
};
use model::{Command, GroupId, Session, TabId};

use crate::settings::Settings;
use crate::store::SessionStore;
use crate::workspace::Workspace;
use crate::{NewGroup, keymap};

struct Harness {
    _dir: tempfile::TempDir,
}

/// Sets up globals and a window whose session has `tabs` ungrouped tabs, the first
/// one focused.
fn open(cx: &mut TestAppContext, tabs: usize) -> (Harness, Entity<Workspace>, &mut VisualTestContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().to_path_buf();
    let cwd = std::env::temp_dir();
    let session = cx.update(|cx| {
        cx.set_global(Settings {
            shell: Some("/bin/sh".into()),
            ..Settings::default()
        });
        let (mut store, _) = SessionStore::load(data, cwd.clone());
        let mut session = Session::new(&mut store.ids, cwd.clone());
        for _ in 1..tabs {
            session
                .apply(
                    Command::NewTab {
                        group: None,
                        cwd: cwd.clone(),
                    },
                    &mut store.ids,
                )
                .unwrap();
        }
        let first = session.tabs[0].id;
        session.apply(Command::Activate(first), &mut store.ids).unwrap();
        cx.set_global(store);
        cx.bind_keys(keymap::default_bindings());
        session
    });
    let key = cx.update(|cx| {
        let s = session.clone();
        cx.update_global::<SessionStore, _>(|store, _| store.add_window(s))
    });
    let (workspace, vcx) = cx.add_window_view(|window, cx| Workspace::new(key, session, window, cx));
    vcx.run_until_parked();
    (Harness { _dir: dir }, workspace, vcx)
}

fn session(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Session {
    ws.read_with(cx, |ws, _| ws.session.clone())
}

fn tab_ids(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<TabId> {
    session(ws, cx).tabs.iter().map(|t| t.id).collect()
}

fn center_of(cx: &mut VisualTestContext, selector: String) -> Point<gpui::Pixels> {
    let selector: &'static str = Box::leak(selector.into_boxed_str());
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not rendered"))
        .center()
}

/// Drags with the left button from one point to another, in small steps.
fn drag(cx: &mut VisualTestContext, from: Point<gpui::Pixels>, to: Point<gpui::Pixels>) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    for step in 1..=8 {
        let t = step as f32 / 8.0;
        let p = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        cx.simulate_mouse_move(p, MouseButton::Left, Modifiers::none());
    }
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn shortcuts_show_beside_hide_and_cap_at_four(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 6);
    for _ in 0..5 {
        cx.simulate_keystrokes("cmd-d");
    }
    let s = session(&ws, cx);
    assert_eq!(s.layout.shown.len(), 4, "a fifth tab is never shown");
    assert_eq!(s.check(), Ok(()));

    cx.simulate_keystrokes("cmd-shift-w");
    let s = session(&ws, cx);
    assert_eq!(s.layout.shown.len(), 3);
    assert_eq!(s.tabs.len(), 6, "hiding never closes a tab");
}

#[gpui::test]
fn hidden_tab_keeps_its_terminal_and_scrollback(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 2);
    cx.simulate_keystrokes("cmd-d");
    let second = session(&ws, cx).layout.focused;
    let terminal_before = ws.read_with(cx, |ws, _| ws.terminal(second).cloned()).unwrap();
    cx.simulate_keystrokes("cmd-shift-w");
    assert!(!session(&ws, cx).layout.shown.contains(&second));
    let terminal_after = ws.read_with(cx, |ws, _| ws.terminal(second).cloned()).unwrap();
    assert_eq!(
        terminal_before.entity_id(),
        terminal_after.entity_id(),
        "same running terminal"
    );
    assert!(
        ws.read_with(cx, |ws, _| ws.view(second).is_none()),
        "hidden tabs are not painted"
    );
}

#[gpui::test]
fn focus_moves_between_panels_with_cmd_alt_arrows(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 2);
    cx.simulate_keystrokes("cmd-d");
    let shown = session(&ws, cx).layout.shown.clone();
    assert_eq!(session(&ws, cx).layout.focused, shown[1]);
    cx.simulate_keystrokes("cmd-alt-left");
    assert_eq!(session(&ws, cx).layout.focused, shown[0]);
    cx.simulate_keystrokes("cmd-alt-right");
    assert_eq!(session(&ws, cx).layout.focused, shown[1]);
}

#[gpui::test]
fn new_tab_and_close_tab_shortcuts(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 1);
    cx.simulate_keystrokes("cmd-t");
    assert_eq!(tab_ids(&ws, cx).len(), 2);
    cx.simulate_keystrokes("cmd-w");
    assert_eq!(tab_ids(&ws, cx).len(), 1);
}

fn new_group(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> GroupId {
    cx.dispatch_action(NewGroup);
    cx.run_until_parked();
    session(ws, cx).groups.last().expect("group created").id
}

#[gpui::test]
fn rename_group_by_typing_enter_saves_escape_cancels(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 1);
    let group = new_group(&ws, cx);
    assert!(
        ws.read_with(cx, |ws, _| ws.group_menu.is_some()),
        "menu opens to name the group"
    );

    // The name is selected, so typing replaces it (IME text goes through the same path).
    cx.simulate_input("api-server");
    cx.simulate_keystrokes("enter");
    assert_eq!(session(&ws, cx).group(group).unwrap().name, "api-server");
    assert!(ws.read_with(cx, |ws, _| ws.group_menu.is_none()));

    ws.update_in(cx, |ws, window, cx| ws.open_group_menu(group, window, cx));
    cx.simulate_input("discarded");
    cx.simulate_keystrokes("escape");
    assert_eq!(
        session(&ws, cx).group(group).unwrap().name,
        "api-server",
        "Esc cancels"
    );
}

#[gpui::test]
fn sidebar_keyboard_navigation_opens_tabs(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 3);
    let ids = tab_ids(&ws, cx);
    cx.simulate_keystrokes("cmd-shift-e down down enter");
    assert_eq!(session(&ws, cx).layout.focused, ids[2]);
}

#[gpui::test]
fn collapse_shortcut_and_sidebar_arrows(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 2);
    let group = new_group(&ws, cx);
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("cmd-shift-[");
    assert!(session(&ws, cx).group(group).unwrap().collapsed);
    cx.simulate_keystrokes("cmd-shift-e");
    ws.update(cx, |ws, cx| {
        ws.sidebar_cursor = Some(crate::workspace::SidebarItem::Group(group));
        cx.notify();
    });
    cx.simulate_keystrokes("right");
    assert!(!session(&ws, cx).group(group).unwrap().collapsed, "→ expands");
    cx.simulate_keystrokes("left");
    assert!(session(&ws, cx).group(group).unwrap().collapsed, "← collapses");
}

#[gpui::test]
fn drag_tab_into_group_and_reorder(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 3);
    let group = new_group(&ws, cx);
    cx.simulate_keystrokes("escape");
    let ungrouped: Vec<TabId> = session(&ws, cx)
        .tabs
        .iter()
        .filter(|t| t.group.is_none())
        .map(|t| t.id)
        .collect();
    assert_eq!(ungrouped.len(), 3);

    // Drop the last ungrouped tab on the group header: it joins the group.
    let from = center_of(cx, format!("tab-{}", ungrouped[2].0));
    let to = center_of(cx, format!("group-{}", group.0));
    drag(cx, from, to);
    let s = session(&ws, cx);
    assert_eq!(s.tab(ungrouped[2]).unwrap().group, Some(group));
    assert_eq!(s.check(), Ok(()));

    // Drop the second ungrouped tab on the upper half of the first: it moves above it.
    let target = {
        let selector: &'static str = Box::leak(format!("tab-{}", ungrouped[0].0).into_boxed_str());
        cx.debug_bounds(selector).unwrap()
    };
    let from = center_of(cx, format!("tab-{}", ungrouped[1].0));
    let to = point(target.center().x, target.origin.y + target.size.height * 0.25);
    drag(cx, from, to);
    let order: Vec<TabId> = session(&ws, cx)
        .tabs
        .iter()
        .filter(|t| t.group.is_none())
        .map(|t| t.id)
        .collect();
    assert_eq!(order, vec![ungrouped[1], ungrouped[0]]);
    // Both were ungrouped, so grouping them is offered.
    assert!(ws.read_with(cx, |ws, _| ws.group_offer.is_some()));
}

#[gpui::test]
fn cmd_click_shows_a_tab_beside(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 3);
    let ids = tab_ids(&ws, cx);
    let row = center_of(cx, format!("tab-{}", ids[2].0));
    cx.simulate_click(row, Modifiers::command());
    cx.run_until_parked();
    let s = session(&ws, cx);
    assert_eq!(s.layout.shown, vec![ids[0], ids[2]]);
    assert_eq!(s.layout.focused, ids[2]);
}

#[gpui::test]
fn dragging_the_gutter_resizes_and_saves_ratios(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 2);
    cx.simulate_keystrokes("cmd-d");
    cx.run_until_parked();
    let gutter = center_of(cx, "gutter-Columns".to_owned());
    // Drag the column gutter 200px to the left.
    drag(cx, gutter, point(gutter.x - gpui::px(200.), gutter.y));
    let columns = session(&ws, cx).layout.ratios.columns;
    assert!(columns < 0.45, "left column got narrower: {columns}");
    assert!(columns >= model::SplitRatios::MIN);
}
