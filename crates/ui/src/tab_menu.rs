//! A tab's right-click menu (sidebar row or panel header): Rename tab, Close tab.
//! Rename edits the name in place in the sidebar; with the rail showing, it uses the
//! palette's rename field instead.

use gpui::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement, Pixels, Point, Styled,
    Subscription, Window, anchored, deferred, div, prelude::*, px, rgb,
};
use model::{Command, TabId};

use crate::palette::PaletteMode;
use crate::text_field::{TextField, TextFieldEvent};
use crate::workspace::{Workspace, display_title};

/// The name field shown in a sidebar row while renaming.
pub(crate) struct InlineRename {
    pub tab: TabId,
    pub field: Entity<TextField>,
    _events: Subscription,
}

impl Workspace {
    pub(crate) fn open_tab_menu(&mut self, tab: TabId, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.tab_menu = Some((tab, position));
        cx.notify();
    }

    pub(crate) fn close_tab_menu(&mut self, cx: &mut Context<Self>) {
        if self.tab_menu.take().is_some() {
            cx.notify();
        }
    }

    /// Closes a tab (⌘W, the sidebar ✕ or the menu). If it is running a program,
    /// asks first, since closing stops the program.
    pub(crate) fn request_close_tab(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_menu = None;
        let running = self.terminal(tab).and_then(|s| {
            let s = s.read(cx);
            (s.exit_code().is_none() && s.core().has_foreground_job())
                .then(|| s.foreground_program().unwrap_or_else(|| "a program".to_owned()))
        });
        let confirm = cx
            .try_global::<crate::settings::Settings>()
            .is_none_or(|s| s.general.confirm_close_running);
        let Some(program) = running.filter(|_| confirm) else {
            return self.close_tab_now(tab, window, cx);
        };
        let title = self.session.tab(tab).map(display_title).unwrap_or_default();
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            &format!("Close “{title}”?"),
            Some(&format!("It is running {program}. Closing the tab stops it.")),
            &["Close Tab", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |ws, window, cx| ws.close_tab_now(tab, window, cx));
            }
        })
        .detach();
    }

    fn close_tab_now(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.as_ref().is_some_and(|r| r.tab == tab) {
            self.renaming = None;
        }
        self.apply(Command::CloseTab(tab), window, cx);
        self.focus_terminal(window, cx);
    }

    /// Starts editing a tab's name in its sidebar row (or the palette, with the rail).
    pub(crate) fn start_rename(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_menu = None;
        if self.rail {
            return self.open_palette(PaletteMode::RenameTab(tab), window, cx);
        }
        let Some(current) = self.session.tab(tab).map(display_title) else {
            return;
        };
        // Make sure the row is visible: expand its group if it is collapsed.
        if let Some(group) = self.session.tab(tab).and_then(|t| t.group)
            && self.session.group(group).is_some_and(|g| g.collapsed)
        {
            self.set_group_collapsed(group, false, window, cx);
        }
        let field = cx.new(|cx| TextField::new(current, "Tab name", cx));
        let events = cx.subscribe_in(
            &field,
            window,
            move |ws, _, event: &TextFieldEvent, window, cx| match event {
                TextFieldEvent::Confirmed(name) => {
                    ws.renaming = None;
                    ws.apply(
                        Command::RenameTab {
                            tab,
                            name: Some(name.clone()),
                        },
                        window,
                        cx,
                    );
                    ws.focus_terminal(window, cx);
                }
                TextFieldEvent::Cancelled => {
                    ws.renaming = None;
                    ws.focus_terminal(window, cx);
                    cx.notify();
                }
                TextFieldEvent::Changed(_) => {}
            },
        );
        field.update(cx, |f, cx| f.focus_and_select_all(window, cx));
        self.renaming = Some(InlineRename {
            tab,
            field,
            _events: events,
        });
        cx.notify();
    }

    /// Ends an inline rename without saving (e.g. clicking elsewhere).
    pub(crate) fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.renaming.take().is_some() {
            cx.notify();
        }
    }
}

pub(crate) fn render(ws: &Workspace, cx: &mut Context<Workspace>) -> Option<AnyElement> {
    let (tab, position) = ws.tab_menu?;
    ws.session.tab(tab)?;
    let item = |id: &'static str, label: &'static str, hint: &'static str, colour: u32| {
        div()
            .id(id)
            .h(px(28.))
            .px(px(8.))
            .flex()
            .items_center()
            .rounded(px(theme::radius::BUTTON))
            .text_color(rgb(colour))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::selection::focused_tab())))
            .child(div().flex_1().child(label))
            .child(div().text_color(rgb(theme::text::faint())).child(hint))
    };
    let menu = div()
        .id("tab-menu")
        .occlude()
        .w(px(200.))
        .p(px(6.))
        .flex()
        .flex_col()
        .rounded(px(theme::radius::POPOVER))
        .bg(rgb(theme::bg::popover()))
        .border_1()
        .border_color(rgb(theme::border::popover()))
        .shadow_lg()
        .font_family(theme::font::UI)
        .text_size(px(theme::size::UI_FONT))
        .on_mouse_down_out(cx.listener(|ws, _, _, cx| ws.close_tab_menu(cx)))
        .child(
            item("tab-menu-rename", "Rename tab", "", theme::text::primary())
                .debug_selector(|| "tab-menu-rename".to_owned())
                .on_click(cx.listener(move |ws, _, window, cx| ws.start_rename(tab, window, cx))),
        )
        .child(
            item("tab-menu-close", "Close tab", "⌘W", theme::status::error_text())
                .debug_selector(|| "tab-menu-close".to_owned())
                .on_click(cx.listener(move |ws, _, window, cx| ws.request_close_tab(tab, window, cx))),
        );
    Some(
        deferred(
            anchored()
                .position(position)
                .snap_to_window_with_margin(px(8.))
                .child(menu),
        )
        .with_priority(2)
        .into_any_element(),
    )
}
