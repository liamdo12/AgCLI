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
        let mut settings = model::settings::Settings::new();
        settings.general.shell = Some("/bin/sh".into());
        cx.set_global(Settings(settings));
        let (mut store, _) = SessionStore::load(data, cwd.clone());
        let mut session = Session::new(&mut store.ids, cwd.clone());
        for _ in 1..tabs {
            session
                .apply(
                    Command::NewTab {
                        group: None,
                        cwd: cwd.clone(),
                        after: None,
                    },
                    &mut store.ids,
                )
                .unwrap();
        }
        let first = session.tabs[0].id;
        session.apply(Command::Activate(first), &mut store.ids).unwrap();
        cx.set_global(store);
        cx.bind_keys(keymap::default_bindings(cx));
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

fn center_of(cx: &mut VisualTestContext, selector: impl Into<String>) -> Point<gpui::Pixels> {
    let selector: &'static str = Box::leak(selector.into().into_boxed_str());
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

fn palette_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    ws.read_with(cx, |ws, _| ws.palette.is_some())
}

#[gpui::test]
fn palette_searches_and_runs_commands(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 2);
    let group = new_group(&ws, cx);
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("cmd-k");
    assert!(palette_open(&ws, cx));
    cx.simulate_input("collapse all");
    cx.simulate_keystrokes("enter");
    assert!(!palette_open(&ws, cx), "running a command closes the palette");
    assert!(session(&ws, cx).group(group).unwrap().collapsed);

    cx.simulate_keystrokes("cmd-k");
    cx.simulate_keystrokes("escape");
    assert!(!palette_open(&ws, cx), "Esc closes the palette");
}

#[gpui::test]
fn palette_tab_key_filters_by_group(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 3);
    let group = new_group(&ws, cx);
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("cmd-k tab");
    let items = ws.update(cx, |ws, cx| crate::palette::result_items(ws, cx));
    let s = session(&ws, cx);
    assert!(!items.is_empty());
    for item in items {
        match item {
            crate::palette::PaletteItem::Tab(t) => assert_eq!(s.tab(t).unwrap().group, Some(group)),
            other => panic!("only the group's tabs are listed, got {other:?}"),
        }
    }
}

#[gpui::test]
fn cmd_g_moves_the_tab_to_a_group(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 2);
    let group = new_group(&ws, cx);
    cx.simulate_input("api");
    cx.simulate_keystrokes("enter");
    let ungrouped = session(&ws, cx)
        .tabs
        .iter()
        .find(|t| t.group.is_none())
        .unwrap()
        .id;
    ws.update_in(cx, |ws, window, cx| ws.activate_tab(ungrouped, window, cx));
    cx.simulate_keystrokes("cmd-g");
    cx.simulate_input("api");
    cx.simulate_keystrokes("enter");
    assert_eq!(session(&ws, cx).tab(ungrouped).unwrap().group, Some(group));
}

#[gpui::test]
fn rename_tab_from_the_palette(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 1);
    cx.dispatch_action(crate::RenameTab);
    cx.simulate_input("build server");
    cx.simulate_keystrokes("enter");
    let s = session(&ws, cx);
    assert_eq!(s.focused_tab().custom_title.as_deref(), Some("build server"));
}

#[gpui::test]
fn cmd_b_toggles_the_rail(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 1);
    cx.simulate_keystrokes("cmd-b");
    assert!(ws.read_with(cx, |ws, _| ws.rail));
    cx.simulate_keystrokes("cmd-b");
    assert!(!ws.read_with(cx, |ws, _| ws.rail));
}

#[gpui::test]
fn option_number_jumps_to_tabs_while_the_terminal_has_focus(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 3);
    let ids = tab_ids(&ws, cx);
    cx.simulate_keystrokes("alt-3");
    assert_eq!(session(&ws, cx).layout.focused, ids[2]);
    cx.simulate_keystrokes("alt-1");
    assert_eq!(session(&ws, cx).layout.focused, ids[0]);
    cx.simulate_keystrokes("alt-9");
    assert_eq!(
        session(&ws, cx).layout.focused,
        ids[0],
        "no 9th tab: nothing happens"
    );
}

#[gpui::test]
fn font_size_shortcuts(cx: &mut TestAppContext) {
    let (_h, _ws, cx) = open(cx, 1);
    let size = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().appearance.font_size);
    let start = size(cx);
    cx.simulate_keystrokes("cmd-= cmd-=");
    assert_eq!(size(cx), start + 2.0);
    cx.simulate_keystrokes("cmd--");
    assert_eq!(size(cx), start + 1.0);
    cx.simulate_keystrokes("cmd-0");
    assert_eq!(size(cx), model::settings::Settings::new().appearance.font_size);
}

#[gpui::test]
fn move_group_to_new_window_keeps_its_running_terminals(cx: &mut TestAppContext) {
    let (_h, ws, vcx) = open(cx, 2);
    let group = new_group(&ws, vcx);
    vcx.simulate_keystrokes("escape");
    let member = session(&ws, vcx).group_tabs(group).next().unwrap().id;
    let terminal = ws.read_with(vcx, |ws, _| ws.terminal(member).cloned()).unwrap();
    ws.update_in(vcx, |ws, window, cx| ws.activate_tab(member, window, cx));
    vcx.dispatch_action(crate::MoveGroupToNewWindow);
    vcx.run_until_parked();
    assert!(
        session(&ws, vcx).group(group).is_none(),
        "the group left this window"
    );
    assert!(session(&ws, vcx).tab(member).is_none());

    let others = vcx.update(|_, cx| crate::windows::workspaces(cx));
    let moved = others
        .into_iter()
        .find(|w| w.entity_id() != ws.entity_id())
        .expect("a new window opened");
    let (moved_session, moved_terminal) =
        moved.read_with(vcx, |w, _| (w.session.clone(), w.terminal(member).cloned()));
    assert!(moved_session.group(group).is_some());
    assert_eq!(
        moved_terminal.unwrap().entity_id(),
        terminal.entity_id(),
        "same running terminal"
    );
}

/// Advances the simulated clock so the 1s poll runs, after giving real processes time.
fn let_time_pass(cx: &mut VisualTestContext, real: std::time::Duration) {
    std::thread::sleep(real);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1100));
    cx.run_until_parked();
}

fn wait_for(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) -> bool {
    for _ in 0..100 {
        if done(cx) {
            return true;
        }
        let_time_pass(cx, std::time::Duration::from_millis(100));
    }
    false
}

#[gpui::test]
fn status_follows_commands_without_shell_integration(cx: &mut TestAppContext) {
    use model::TabStatus;
    let (_h, ws, cx) = open(cx, 2);
    let tab = session(&ws, cx).layout.focused;
    let terminal = ws.read_with(cx, |ws, _| ws.terminal(tab).cloned()).unwrap();
    let status = |cx: &mut VisualTestContext| session(&ws, cx).tab(tab).unwrap().status;

    terminal.read_with(cx, |t, _| t.write(b"sleep 2\r".to_vec()));
    assert!(
        wait_for(cx, |cx| status(cx) == TabStatus::Running),
        "sleep shows Running"
    );
    assert!(
        wait_for(cx, |cx| status(cx) == TabStatus::Idle),
        "back to Idle when it ends (no exit code without integration)"
    );

    // A bell in a hidden tab shows Bell until that tab is focused.
    let other = tab_ids(&ws, cx).into_iter().find(|t| *t != tab).unwrap();
    let other_terminal = ws.read_with(cx, |ws, _| ws.terminal(other).cloned()).unwrap();
    other_terminal.read_with(cx, |t, _| t.write(b"printf '\\a'\r".to_vec()));
    assert!(wait_for(cx, |cx| session(&ws, cx).tab(other).unwrap().status
        == TabStatus::Bell));
    ws.update_in(cx, |ws, window, cx| ws.activate_tab(other, window, cx));
    assert_ne!(
        session(&ws, cx).tab(other).unwrap().status,
        TabStatus::Bell,
        "focus clears the bell"
    );

    terminal.read_with(cx, |t, _| t.write(b"exit 3\r".to_vec()));
    assert!(
        wait_for(cx, |cx| status(cx) == TabStatus::Error { code: 3 }),
        "shell exit code becomes the status"
    );
}

#[gpui::test]
fn program_status_reports_drive_a_hidden_tab_and_notify(cx: &mut TestAppContext) {
    use model::TabStatus;
    cx.update(|cx| cx.set_app_identity("dev.verticaltabterminal.test", "AgCLI"));
    let (_h, ws, cx) = open(cx, 2);
    let focused = session(&ws, cx).layout.focused;
    let hidden = tab_ids(&ws, cx).into_iter().find(|t| *t != focused).unwrap();
    assert!(!session(&ws, cx).is_shown(hidden));
    let terminal = ws.read_with(cx, |ws, _| ws.terminal(hidden).cloned()).unwrap();
    let status = |cx: &mut VisualTestContext| session(&ws, cx).tab(hidden).unwrap().status;

    // What Claude Code sends (captured from 2.1.345): blocked with a base64 summary
    // ("approve Bash: ls"), then working and done. `sleep` keeps a program in front,
    // as Claude Code would be.
    let script = "sh -c \"printf '\\033]7501;state=blocked:app=claude-code:kind=permission:msg=YXBwcm92ZSBCYXNoOiBscw==\\007'; \
                  sleep 2; printf '\\033]7501;state=working:app=claude-code\\007'; sleep 1; \
                  printf '\\033]7501;state=done:app=claude-code\\007'; sleep 4\"\r";
    terminal.read_with(cx, |t, _| t.write(script.as_bytes().to_vec()));
    assert!(
        wait_for(cx, |cx| status(cx) == TabStatus::NeedsYou),
        "blocked shows Needs you"
    );
    assert!(
        session(&ws, cx).tab(hidden).unwrap().claude,
        "reported app marks the tab as Claude"
    );
    let shown = cx.shown_system_notifications();
    let needs = shown
        .iter()
        .find(|n| n.title.contains("Claude needs you"))
        .expect("a notification for the hidden tab");
    assert_eq!(needs.body.as_ref(), "approve Bash: ls");

    assert!(
        wait_for(cx, |cx| status(cx) == TabStatus::Done),
        "working then done"
    );
    assert!(
        cx.shown_system_notifications()
            .iter()
            .any(|n| n.title.contains("Claude finished")),
        "done notifies too"
    );
    // When the program quits, its reports go and the shell's status shows again.
    assert!(wait_for(cx, |cx| !session(&ws, cx).tab(hidden).unwrap().claude));
    assert_ne!(status(cx), TabStatus::NeedsYou);

    // A tab on screen gets the status but no notification.
    let before = cx.shown_system_notifications().len();
    let visible = ws.read_with(cx, |ws, _| ws.terminal(focused).cloned()).unwrap();
    visible.read_with(cx, |t, _| {
        t.write(b"sh -c \"printf '\\033]7501;state=blocked:app=claude-code\\007'; sleep 3\"\r".to_vec())
    });
    assert!(wait_for(cx, |cx| session(&ws, cx).tab(focused).unwrap().status
        == TabStatus::NeedsYou));
    assert_eq!(cx.shown_system_notifications().len(), before);
}

#[gpui::test]
fn clicking_a_notification_opens_its_tab(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 2);
    let focused = session(&ws, cx).layout.focused;
    let hidden = tab_ids(&ws, cx).into_iter().find(|t| *t != focused).unwrap();
    let key = ws.read_with(cx, |ws, _| ws.key);
    cx.update(|_, cx| {
        cx.defer(move |cx| {
            let response = gpui::SystemNotificationResponse {
                tag: crate::notify::tag(key, hidden).into(),
                action_id: None,
            };
            crate::notify::handle_response(response, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(session(&ws, cx).layout.focused, hidden);
    assert!(session(&ws, cx).is_shown(hidden));
}

#[gpui::test]
fn a_collapsed_group_shows_that_a_tab_needs_you(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 2);
    let focused = session(&ws, cx).layout.focused;
    let hidden = tab_ids(&ws, cx).into_iter().find(|t| *t != focused).unwrap();
    let apply = |cx: &mut VisualTestContext, command: model::Command| {
        ws.update_in(cx, |ws, window, cx| ws.apply(command, window, cx));
        cx.run_until_parked();
    };
    let new_group = model::Command::NewGroup {
        tabs: vec![hidden],
        cwd: "/".into(),
    };
    apply(cx, new_group);
    let group = session(&ws, cx).tab(hidden).unwrap().group.unwrap();
    let selector: &'static str = Box::leak(format!("group-needs-you-{}", group.0).into_boxed_str());
    let needs_you = model::Command::SetStatus {
        tab: hidden,
        status: model::TabStatus::NeedsYou,
    };
    apply(
        cx,
        model::Command::SetGroupCollapsed {
            group,
            collapsed: true,
        },
    );
    assert!(cx.debug_bounds(selector).is_none());
    apply(cx, needs_you);
    assert!(cx.debug_bounds(selector).is_some());
}

#[gpui::test]
fn program_status_survives_polls_when_the_program_is_the_shell(cx: &mut TestAppContext) {
    use model::TabStatus;
    let (_h, ws, cx) = open(cx, 1);
    let tab = session(&ws, cx).layout.focused;
    let terminal = ws.read_with(cx, |ws, _| ws.terminal(tab).cloned()).unwrap();
    let status = |cx: &mut VisualTestContext| session(&ws, cx).tab(tab).unwrap().status;
    // `exec` replaces the shell, so the reporting program is the shell's own process
    // group (as with `exec claude`, or Claude Code set as the shell).
    terminal.read_with(cx, |t, _| {
        t.write(b"exec sh -c \"printf '\\033]7501;state=blocked:app=claude-code\\007'; sleep 6\"\r".to_vec())
    });
    assert!(wait_for(cx, |cx| status(cx) == TabStatus::NeedsYou));
    for _ in 0..3 {
        let_time_pass(cx, std::time::Duration::from_millis(200));
    }
    assert_eq!(status(cx), TabStatus::NeedsYou, "the 1 s poll keeps the report");
    assert!(session(&ws, cx).tab(tab).unwrap().claude);
}

#[gpui::test]
fn bad_settings_keep_the_last_good_ones_and_block_saving(cx: &mut TestAppContext) {
    let (_h, _ws, cx) = open(cx, 1);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(
        &path,
        r#"{ "version": 2, "appearance": { "fontSize": 15 }, "future": { "x": 1 } }"#,
    )
    .unwrap();
    cx.update(|_, cx| crate::settings_watch::init(dir.path(), cx));
    let font = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Settings>().appearance.font_size);
    assert_eq!(font(cx), 15.0);

    let broken = "{\n  \"version\": 2,\n  \"appearance\": { \"fontSize\": 15,, }\n}";
    std::fs::write(&path, broken).unwrap();
    cx.update(|_, cx| crate::settings_watch::reload(&path, cx));
    assert_eq!(font(cx), 15.0, "the last good settings stay in effect");
    let problem = cx
        .update(|_, cx| cx.global::<crate::settings::SettingsProblem>().0.clone())
        .unwrap();
    assert!(problem.blocking);
    assert!(problem.message.contains("line 3"), "{}", problem.message);
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("settings-problem").is_some(),
        "the status bar shows the problem"
    );
    let saved = cx.update(|_, cx| crate::settings_watch::update(cx, |s| s.appearance.font_size = 18.0));
    assert!(saved.is_err(), "nothing is saved while the file is broken");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        broken,
        "the broken file is untouched"
    );

    std::fs::write(
        &path,
        r#"{ "version": 2, "appearance": { "fontSize": 16 }, "future": { "x": 1 } }"#,
    )
    .unwrap();
    cx.update(|_, cx| crate::settings_watch::reload(&path, cx));
    assert_eq!(font(cx), 16.0);
    let problem = cx
        .update(|_, cx| cx.global::<crate::settings::SettingsProblem>().0.clone())
        .unwrap();
    assert!(!problem.blocking, "only the unknown key is mentioned");

    let applied = cx.update(|_, cx| crate::settings_watch::update(cx, |s| s.appearance.font_size = 17.0));
    assert_eq!(applied, Ok(1), "applied to the one open tab");
    assert_eq!(font(cx), 17.0, "applied at once");
    assert!(
        wait_for(cx, |_| std::fs::read_to_string(&path).unwrap().contains("17.0")),
        "then saved"
    );
    let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        written["future"]["x"], 1,
        "keys from a newer version survive the write"
    );
}

#[gpui::test]
fn version_one_settings_are_migrated_with_a_backup(cx: &mut TestAppContext) {
    let (_h, _ws, cx) = open(cx, 1);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let v1 = r#"{ "font_family": "JetBrains Mono", "font_size": 14.0, "line_height": 21.0, "option_as_meta": "both" }"#;
    std::fs::write(&path, v1).unwrap();
    cx.update(|_, cx| crate::settings_watch::init(dir.path(), cx));
    let s = cx.update(|_, cx| cx.global::<Settings>().0.clone());
    assert_eq!(s.appearance.font_size, 14.0);
    assert_eq!(s.line_height(), 21.0);
    assert_eq!(s.keyboard.option_as_meta, model::settings::OptionAsMeta::Both);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("settings.json.v1.bak")).unwrap(),
        v1
    );
    let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["version"], 2);
}

#[gpui::test]
fn a_held_letter_repeats_into_the_shell(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 1);
    let tab = session(&ws, cx).layout.focused;
    let terminal = ws.read_with(cx, |ws, _| ws.terminal(tab).cloned()).unwrap();
    let held = gpui::KeyDownEvent {
        keystroke: {
            let mut k = gpui::Keystroke::parse("z").unwrap();
            k.key_char = Some("z".into());
            k
        },
        is_held: true,
        prefer_character_input: false,
    };
    for _ in 0..3 {
        cx.simulate_event(held.clone());
    }
    let echoed = |cx: &mut VisualTestContext| {
        terminal.read_with(cx, |t, _| {
            let term = t.core().term().lock();
            (0..5)
                .map(|row| term::links::row_text(&term, row).0)
                .collect::<String>()
        })
    };
    assert!(
        wait_for(cx, |cx| echoed(cx).contains("zzz")),
        "repeats reach the shell: {:?}",
        echoed(cx)
    );
}

#[gpui::test]
fn close_button_closes_any_tab(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 3);
    let ids = tab_ids(&ws, cx);
    let focused = session(&ws, cx).layout.focused;
    let other = *ids.iter().find(|t| **t != focused).unwrap();
    let button = center_of(cx, format!("close-tab-{}", other.0));
    cx.simulate_click(button, Modifiers::none());
    cx.run_until_parked();
    let s = session(&ws, cx);
    assert!(s.tab(other).is_none(), "the clicked tab is closed");
    assert_eq!(s.layout.focused, focused, "the focused tab stays focused");
    assert!(
        ws.read_with(cx, |ws, _| ws.terminal(other).is_none()),
        "its process is stopped"
    );
}

fn right_click(cx: &mut VisualTestContext, selector: String) {
    let at = center_of(cx, selector);
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn right_click_rename_edits_the_tab_name_in_place(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 2);
    let tab = tab_ids(&ws, cx)[1];
    right_click(cx, format!("tab-{}", tab.0));
    assert_eq!(ws.read_with(cx, |ws, _| ws.tab_menu.map(|(t, _)| t)), Some(tab));

    let rename = center_of(cx, "tab-menu-rename".to_owned());
    cx.simulate_click(rename, Modifiers::none());
    cx.run_until_parked();
    assert!(ws.read_with(cx, |ws, _| ws.renaming.as_ref().map(|r| r.tab)) == Some(tab));
    cx.simulate_input("logs");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        session(&ws, cx).tab(tab).unwrap().custom_title.as_deref(),
        Some("logs")
    );
    assert!(ws.read_with(cx, |ws, _| ws.renaming.is_none()));

    // Esc leaves the name as it was.
    right_click(cx, format!("tab-{}", tab.0));
    let rename = center_of(cx, "tab-menu-rename".to_owned());
    cx.simulate_click(rename, Modifiers::none());
    cx.simulate_input("discarded");
    cx.simulate_keystrokes("escape");
    assert_eq!(
        session(&ws, cx).tab(tab).unwrap().custom_title.as_deref(),
        Some("logs")
    );
}

#[gpui::test]
fn right_click_close_tab(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 2);
    let tab = tab_ids(&ws, cx)[1];
    right_click(cx, format!("tab-{}", tab.0));
    let close = center_of(cx, "tab-menu-close".to_owned());
    cx.simulate_click(close, Modifiers::none());
    cx.run_until_parked();
    assert!(session(&ws, cx).tab(tab).is_none());
    assert!(ws.read_with(cx, |ws, _| ws.tab_menu.is_none()));
}

#[gpui::test]
fn closing_a_tab_that_runs_a_program_asks_first(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 2);
    let tab = session(&ws, cx).layout.focused;
    let terminal = ws.read_with(cx, |ws, _| ws.terminal(tab).cloned()).unwrap();
    terminal.read_with(cx, |t, _| t.write(b"sleep 30\r".to_vec()));
    assert!(wait_for(cx, |cx| terminal
        .read_with(cx, |t, _| t.core().has_foreground_job())));

    cx.simulate_keystrokes("cmd-w");
    assert!(cx.has_pending_prompt(), "a running program makes ⌘W ask");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(session(&ws, cx).tab(tab).is_some(), "Cancel keeps the tab");

    cx.simulate_keystrokes("cmd-w");
    cx.simulate_prompt_answer("Close Tab");
    cx.run_until_parked();
    assert!(session(&ws, cx).tab(tab).is_none(), "Close Tab closes it");

    // An idle tab closes without asking.
    let idle = session(&ws, cx).layout.focused;
    let button = center_of(cx, format!("close-tab-{}", idle.0));
    let before = tab_ids(&ws, cx).len();
    cx.simulate_click(button, Modifiers::none());
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(
        tab_ids(&ws, cx).len(),
        before,
        "closing the last tab closes the window instead"
    );
}

/// Clicks the centre of an element found by its debug selector.
fn click(cx: &mut VisualTestContext, selector: &str) {
    let at = center_of(cx, selector);
    cx.simulate_click(at, Modifiers::none());
}

/// Opens a workspace whose settings come from a writable temp settings.json.
fn open_with_settings(
    cx: &mut TestAppContext,
) -> (
    Harness,
    Entity<Workspace>,
    &mut VisualTestContext,
    tempfile::TempDir,
) {
    let (h, ws, vcx) = open(cx, 1);
    let dir = tempfile::tempdir().unwrap();
    vcx.update(|_, cx| crate::settings_watch::init(dir.path(), cx));
    (h, ws, vcx, dir)
}

fn settings_now(cx: &mut VisualTestContext) -> model::settings::Settings {
    cx.update(|_, cx| cx.global::<Settings>().0.clone())
}

#[gpui::test]
fn settings_screen_opens_searches_and_closes(cx: &mut TestAppContext) {
    let (_h, ws, cx, _dir) = open_with_settings(cx);
    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings-screen").is_some(), "⌘, opens Settings");
    assert!(ws.read_with(cx, |ws, _| ws.settings_screen.is_some()));
    assert!(
        cx.debug_bounds("row-general.shell").is_some(),
        "General is the first page"
    );

    cx.simulate_input("zoom");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("row-appearance.fontSize").is_some(),
        "search finds by keyword"
    );
    assert!(
        cx.debug_bounds("row-general.shell").is_none(),
        "other rows are filtered out"
    );

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("settings-screen").is_none(),
        "Esc returns to the terminal"
    );
}

#[gpui::test]
fn settings_controls_apply_at_once_and_save(cx: &mut TestAppContext) {
    let (_h, _ws, cx, dir) = open_with_settings(cx);
    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    let before = settings_now(cx).general.login_shell;
    click(cx, "switch-general.loginShell");
    cx.run_until_parked();
    assert_eq!(
        settings_now(cx).general.login_shell,
        !before,
        "the switch applies at once"
    );
    assert!(
        cx.debug_bounds("settings-toast").is_some(),
        "a confirmation is shown"
    );

    click(cx, "section-Appearance");
    cx.run_until_parked();
    let size = settings_now(cx).appearance.font_size;
    click(cx, "inc-appearance.fontSize");
    cx.run_until_parked();
    assert_eq!(settings_now(cx).appearance.font_size, size + 1.0);
    click(cx, "choice-appearance.cursorShape-bar");
    cx.run_until_parked();
    assert_eq!(
        settings_now(cx).appearance.cursor_shape,
        model::settings::CursorShape::Bar
    );

    let path = dir.path().join("settings.json");
    assert!(
        wait_for(cx, |_| std::fs::read_to_string(&path)
            .unwrap_or_default()
            .contains("\"cursorShape\": \"bar\"")),
        "changes are saved to settings.json"
    );
    let saved = model::settings::load_settings(&path).unwrap().settings;
    assert_eq!(saved.appearance.font_size, size + 1.0);
    assert_eq!(saved.general.login_shell, !before);
}

#[gpui::test]
fn theme_cards_switch_the_palette(cx: &mut TestAppContext) {
    let (_h, _ws, cx, _dir) = open_with_settings(cx);
    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    click(cx, "section-Appearance");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("appearance-preview").is_some(),
        "the live preview is shown"
    );
    click(cx, "theme-light");
    cx.run_until_parked();
    assert_eq!(settings_now(cx).appearance.theme, "light");
    // The active palette is shared by every test running in this process, so check the
    // palette the setting selects rather than the shared one.
    let chosen = |cx: &mut VisualTestContext| {
        let theme = settings_now(cx).appearance.theme;
        crate::appearance::palette_for(&theme, true, &crate::store::data_dir())
    };
    assert!(!chosen(cx).is_dark, "the light palette is selected");
    click(cx, "theme-dark");
    cx.run_until_parked();
    assert!(chosen(cx).is_dark);
}

#[gpui::test]
fn pages_not_built_yet_say_so(cx: &mut TestAppContext) {
    let (_h, _ws, cx, _dir) = open_with_settings(cx);
    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    click(cx, "section-ClaudeCode");
    cx.run_until_parked();
    assert!(cx.debug_bounds("coming-next").is_some());
    click(cx, "back-to-terminal");
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings-screen").is_none());
}

fn open_settings_section(cx: &mut VisualTestContext, section: &str) {
    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    click(cx, &format!("section-{section}"));
    cx.run_until_parked();
}

#[gpui::test]
fn most_tabs_on_screen_trims_the_layout(cx: &mut TestAppContext) {
    let (_h, ws, cx, _dir) = open_with_settings(cx);
    for _ in 0..3 {
        cx.simulate_keystrokes("cmd-t");
        cx.simulate_keystrokes("cmd-d");
    }
    cx.run_until_parked();
    assert!(session(&ws, cx).layout.shown.len() >= 3);
    open_settings_section(cx, "TabsGroups");
    click(cx, "max-shown-2");
    cx.run_until_parked();
    let s = session(&ws, cx);
    assert_eq!(s.max_shown, 2);
    assert_eq!(s.layout.shown.len(), 2, "extra panels go off screen");
    assert!(!s.can_show_beside());
}

#[gpui::test]
fn group_presets_are_offered_for_new_groups(cx: &mut TestAppContext) {
    let (_h, ws, cx, _dir) = open_with_settings(cx);
    open_settings_section(cx, "TabsGroups");
    click(cx, "preset-add");
    cx.run_until_parked();
    let presets = settings_now(cx).tabs.group_presets;
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0].name, "Preset 1");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    ws.update_in(cx, |ws, window, cx| ws.new_group(window, cx));
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |ws, _| ws.palette.as_ref().map(|p| p.mode))
            == Some(crate::palette::PaletteMode::NewGroup),
        "with presets, New group asks which one"
    );
    ws.update_in(cx, |ws, window, cx| {
        ws.run_palette_item(crate::palette::PaletteItem::Preset(Some(0)), window, cx)
    });
    cx.run_until_parked();
    let s = session(&ws, cx);
    let group = s.groups.last().expect("a group was made");
    assert_eq!(group.name, "Preset 1");
    assert_eq!(group.color, presets[0].color);
}

#[gpui::test]
fn shortcuts_can_be_recorded_and_reset(cx: &mut TestAppContext) {
    let (_h, ws, cx, _dir) = open_with_settings(cx);
    open_settings_section(cx, "Keyboard");
    // The row may be below the visible part of the page; start recording as its button does.
    let screen = ws
        .read_with(cx, |ws, _| ws.settings_screen.as_ref().map(|(s, _)| s.clone()))
        .unwrap();
    screen.update_in(cx, |s, window, cx| {
        s.start_recording("workspace::NewTab".into(), None, window, cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("key-recorder").is_some());

    cx.simulate_keystrokes("x");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("record-message").is_some(),
        "plain keys are refused"
    );
    cx.simulate_keystrokes("cmd-k");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("record-message").is_some(),
        "keys used by another action are refused"
    );
    let tabs_before = session(&ws, cx).tabs.len();
    cx.simulate_keystrokes("cmd-y");
    cx.run_until_parked();
    assert_eq!(
        session(&ws, cx).tabs.len(),
        tabs_before,
        "recording doesn't run the shortcut"
    );
    assert!(cx.debug_bounds("key-recorder").is_none());
    let file =
        std::fs::read_to_string(crate::store::data_dir().join(crate::keymap::USER_FILE)).unwrap_or_default();
    assert!(file.contains("\"cmd-y\": \"workspace::NewTab\""), "{file}");

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-y");
    cx.run_until_parked();
    assert_eq!(
        session(&ws, cx).tabs.len(),
        tabs_before + 1,
        "the new shortcut works at once"
    );

    open_settings_section(cx, "Keyboard");
    let screen = ws
        .read_with(cx, |ws, _| ws.settings_screen.as_ref().map(|(s, _)| s.clone()))
        .unwrap();
    screen.update(cx, |s, cx| s.reset_shortcut("workspace::NewTab", None, cx));
    cx.run_until_parked();
    let file =
        std::fs::read_to_string(crate::store::data_dir().join(crate::keymap::USER_FILE)).unwrap_or_default();
    assert!(
        !file.contains("workspace::NewTab"),
        "reset removes the change: {file}"
    );
}

#[gpui::test]
fn diagnostics_switch_shows_the_overlay(cx: &mut TestAppContext) {
    let (_h, _ws, cx, _dir) = open_with_settings(cx);
    open_settings_section(cx, "Advanced");
    click(cx, "switch-advanced.diagnostics");
    cx.run_until_parked();
    assert!(settings_now(cx).advanced.diagnostics);
    assert!(cx.update(|_, cx| {
        cx.try_global::<crate::diagnostics::DiagnosticsOverlay>()
            .is_some_and(|o| o.0)
    }));
    click(cx, "switch-advanced.diagnostics");
    cx.run_until_parked();
    assert!(!cx.update(|_, cx| {
        cx.try_global::<crate::diagnostics::DiagnosticsOverlay>()
            .is_some_and(|o| o.0)
    }));
}

fn hover_over(cx: &mut VisualTestContext, selector: String) {
    let at = center_of(cx, selector);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
}

fn card_open(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("hover-card").is_some()
}

#[gpui::test]
fn collapsed_groups_show_a_red_tab_count(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 3);
    let ids = tab_ids(&ws, cx);
    ws.update_in(cx, |ws, window, cx| {
        ws.apply(
            Command::NewGroup {
                tabs: vec![ids[0], ids[1]],
                cwd: "/tmp".into(),
            },
            window,
            cx,
        )
    });
    let group = session(&ws, cx).groups[0].id;
    ws.update_in(cx, |ws, window, cx| {
        ws.set_group_collapsed(group, true, window, cx)
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds(Box::leak(format!("group-count-{}", group.0).into_boxed_str()))
            .is_some()
    );
    cx.simulate_keystrokes("cmd-b");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds(Box::leak(
            format!("rail-group-count-{}", group.0).into_boxed_str()
        ))
        .is_some(),
        "the rail tile shows the count too"
    );
}

#[gpui::test]
fn hovering_a_tab_shows_its_card_after_the_delay(cx: &mut TestAppContext) {
    let (_h, ws, cx) = open(cx, 3);
    let ids = tab_ids(&ws, cx);
    hover_over(cx, format!("tab-{}", ids[1].0));
    assert!(!card_open(cx), "not before the delay");
    cx.executor().advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    assert!(card_open(cx), "after the 0.5 s delay");
    assert_eq!(ws.read_with(cx, |ws, _| ws.hover.shown), Some(ids[1]));

    // Moving to another tab switches the card at once.
    hover_over(cx, format!("tab-{}", ids[2].0));
    assert_eq!(
        ws.read_with(cx, |ws, _| ws.hover.shown),
        Some(ids[2]),
        "no second delay"
    );
    assert!(card_open(cx));

    // Any key hides it.
    cx.simulate_keystrokes("shift");
    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    assert!(!card_open(cx), "a key press hides the card");
}

#[gpui::test]
fn hover_cards_can_be_turned_off(cx: &mut TestAppContext) {
    let (_h, ws, cx, _dir) = open_with_settings(cx);
    cx.update(|_, cx| {
        let _ = crate::settings_watch::update(cx, |s| s.tabs.hover_preview = false);
    });
    cx.simulate_keystrokes("cmd-t");
    cx.run_until_parked();
    let ids = tab_ids(&ws, cx);
    hover_over(cx, format!("tab-{}", ids[0].0));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1200));
    cx.run_until_parked();
    assert!(!card_open(cx));
}

fn set_horizontal(cx: &mut VisualTestContext, on: bool) {
    cx.update(|_, cx| {
        let position = if on {
            model::settings::TabPosition::Horizontal
        } else {
            model::settings::TabPosition::Vertical
        };
        let _ = crate::settings_watch::update(cx, |s| s.tabs.position = position);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn switching_to_horizontal_tabs_keeps_everything(cx: &mut TestAppContext) {
    let (_h, ws, cx, _dir) = open_with_settings(cx);
    cx.simulate_keystrokes("cmd-t cmd-d cmd-b");
    cx.run_until_parked();
    let before = session(&ws, cx);
    assert!(ws.read_with(cx, |ws, _| ws.rail), "the rail is showing");

    set_horizontal(cx, true);
    assert!(cx.debug_bounds("tab-strip").is_some());
    assert!(
        cx.debug_bounds("rail").is_none() && cx.debug_bounds("tab-list").is_none(),
        "no sidebar"
    );
    assert!(cx.debug_bounds("toggle-sidebar").is_none(), "no sidebar button");
    for t in &before.tabs {
        assert!(
            cx.debug_bounds(Box::leak(format!("strip-tab-{}", t.id.0).into_boxed_str()))
                .is_some()
        );
    }
    assert_eq!(
        session(&ws, cx),
        before,
        "tabs, order, focus and layout are unchanged"
    );
    cx.simulate_keystrokes("cmd-b");
    cx.run_until_parked();

    set_horizontal(cx, false);
    assert!(cx.debug_bounds("tab-strip").is_none());
    assert!(ws.read_with(cx, |ws, _| ws.rail), "the rail comes back as it was");
}

#[gpui::test]
fn the_strip_scrolls_and_keeps_the_focused_tab_visible(cx: &mut TestAppContext) {
    let (_h, ws, cx, _dir) = open_with_settings(cx);
    set_horizontal(cx, true);
    for _ in 0..24 {
        cx.simulate_keystrokes("cmd-t");
    }
    cx.run_until_parked();
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("strip-right").is_some() || cx.debug_bounds("strip-left").is_some(),
        "arrows appear"
    );
    let focused = session(&ws, cx).layout.focused;
    let tab = cx
        .debug_bounds(Box::leak(format!("strip-tab-{}", focused.0).into_boxed_str()))
        .unwrap();
    let strip = cx.debug_bounds("tab-strip").unwrap();
    assert!(
        tab.left() >= strip.left() && tab.right() <= strip.right(),
        "the newest (focused) tab is scrolled into view: {tab:?} in {strip:?}"
    );
    assert!(
        f32::from(tab.size.width) >= crate::tab_strip::MIN_TAB - 0.5,
        "tabs never get narrower than the minimum"
    );
}

#[gpui::test]
fn strip_chips_collapse_groups_and_take_dropped_tabs(cx: &mut TestAppContext) {
    let (_h, ws, cx, _dir) = open_with_settings(cx);
    cx.simulate_keystrokes("cmd-t cmd-t");
    cx.run_until_parked();
    let ids = tab_ids(&ws, cx);
    ws.update_in(cx, |ws, window, cx| {
        ws.apply(
            Command::NewGroup {
                tabs: vec![ids[0]],
                cwd: "/tmp".into(),
            },
            window,
            cx,
        )
    });
    ws.update_in(cx, |ws, window, cx| ws.close_group_menu(window, cx));
    set_horizontal(cx, true);
    let group = session(&ws, cx).groups[0].id;

    // Drag an ungrouped tab onto the chip: it joins the group.
    let from = center_of(cx, format!("strip-tab-{}", ids[2].0));
    let to = center_of(cx, format!("strip-group-{}", group.0));
    drag(cx, from, to);
    assert_eq!(session(&ws, cx).tab(ids[2]).unwrap().group, Some(group));

    // Clicking the chip collapses the group and shows the red count.
    click(cx, &format!("strip-group-{}", group.0));
    cx.run_until_parked();
    assert!(session(&ws, cx).group(group).unwrap().collapsed);
    assert!(
        cx.debug_bounds(Box::leak(
            format!("strip-group-count-{}", group.0).into_boxed_str()
        ))
        .is_some()
    );
}

fn screen_of(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<crate::settings_ui::SettingsScreen> {
    ws.read_with(cx, |ws, _| ws.settings_screen.as_ref().map(|(s, _)| s.clone()))
        .expect("settings open")
}

#[gpui::test]
fn export_reset_import_gives_the_same_settings_and_undo_restores(cx: &mut TestAppContext) {
    let (_h, ws, cx, dir) = open_with_settings(cx);
    let data = crate::store::data_dir();
    // Some state worth moving: a setting, a preset, a shortcut and a theme.
    cx.update(|_, cx| {
        let _ = crate::settings_watch::update(cx, |s| {
            s.appearance.font_size = 16.0;
            s.tabs.group_presets.push(model::settings::GroupPreset {
                name: "API".into(),
                color: model::GroupColor::Green,
                folder: None,
            });
        });
    });
    std::fs::create_dir_all(data.join("themes")).unwrap();
    std::fs::write(
        data.join("themes/Nord.json"),
        r##"{"base":"dark","colors":{"accent":"#88C0D0"}}"##,
    )
    .unwrap();
    std::fs::write(
        data.join("keymap.json"),
        r#"[{"bindings":{"cmd-y":"workspace::NewTab"}}]"#,
    )
    .unwrap();
    cx.run_until_parked();
    let original = settings_now(cx);

    let file = dir.path().join("backup.vttconfig");
    let snapshot = cx.update(|_, cx| crate::import_export::snapshot(cx, None));
    let removed =
        crate::import_export::export_to(&file, &snapshot, &model::vttconfig::SectionId::ALL, "").unwrap();
    assert!(removed.is_empty());

    // A "clean install": defaults, no shortcuts, no themes.
    cx.update(|_, cx| crate::settings_watch::reset_all(cx));
    std::fs::remove_file(data.join("keymap.json")).unwrap();
    std::fs::remove_dir_all(data.join("themes")).unwrap();
    cx.run_until_parked();
    let clean_settings = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert_eq!(settings_now(cx).appearance.font_size, 13.0);

    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    let screen = screen_of(&ws, cx);
    screen.update(cx, |s, cx| s.open_import(file.clone(), cx));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("import-panel").is_some(),
        "the preview is shown before anything changes"
    );
    click(cx, "import-expand-settings");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("import-changes-settings").is_some(),
        "each change is listed"
    );
    click(cx, "import-mode-Replace");
    cx.run_until_parked();
    click(cx, "import-apply");
    cx.run_until_parked();

    let after = settings_now(cx);
    assert_eq!(after, original, "the same settings and presets come back");
    assert!(
        std::fs::read_to_string(data.join("keymap.json"))
            .unwrap()
            .contains("cmd-y")
    );
    assert_eq!(crate::appearance::custom_themes(&data), vec!["Nord".to_owned()]);

    // Undo puts the clean state back exactly.
    screen.update(cx, |s, cx| s.undo_import(cx));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("settings.json")).unwrap(),
        clean_settings
    );
    assert!(!data.join("keymap.json").exists());
    assert!(crate::appearance::custom_themes(&data).is_empty());
    assert_eq!(settings_now(cx).appearance.font_size, 13.0);
}

#[gpui::test]
fn a_broken_file_changes_nothing(cx: &mut TestAppContext) {
    let (_h, ws, cx, dir) = open_with_settings(cx);
    let before = std::fs::read_to_string(dir.path().join("settings.json")).unwrap_or_default();
    let file = dir.path().join("bad.vttconfig");
    std::fs::write(
        &file,
        r#"{"format":"vttconfig","formatVersion":1,"sections":{"settings":{"appearance":{"fontSize":500}}}}"#,
    )
    .unwrap();
    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    let screen = screen_of(&ws, cx);
    screen.update(cx, |s, cx| s.open_import(file.clone(), cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("import-error").is_some());
    assert!(
        cx.debug_bounds("import-panel").is_none(),
        "no preview for a bad file"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("settings.json")).unwrap_or_default(),
        before
    );
}
