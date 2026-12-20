//! Tab hover cards (like Chrome's): after a short delay over a tab, a card shows its
//! status, group, folder, last lines of output, program and a hint. While a card is open
//! (or just closed), moving to another tab switches it at once. Clicks, scrolling, key
//! presses, menus and leaving the tab hide it.
//!
//! [`HoverState`] is the pure timing logic; [`render`] draws the card for the workspace.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, Pixels, SharedString, Styled, Window, div,
    prelude::*, px, rgb,
};
use model::{TabId, TabStatus};
use term::preview::PreviewLine;

use crate::workspace::{Workspace, display_path, display_title};

/// After a card closes, hovering another tab within this time opens its card at once.
pub const WARM: Duration = Duration::from_millis(300);
pub const CARD_WIDTH: f32 = 320.0;
const OUTPUT_LINES: usize = 6;

/// Where the hovered tab is, so the card can sit beside or below it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    /// Sidebar row or rail tile: card to the right of `right_edge`, top near `y`.
    Beside { right_edge: f32, y: f32 },
    /// Horizontal tab strip: card below `bottom`, left near `x`.
    Below { x: f32, bottom: f32 },
}

/// What the workspace should do after an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverAction {
    None,
    /// Start a timer; when it fires, call [`HoverState::elapsed`] with this generation.
    Wait(u64, Duration),
    /// The card changed (shown, switched or hidden): redraw.
    Redraw,
}

#[derive(Clone, Debug, Default)]
pub struct HoverState {
    /// The tab whose card is showing.
    pub shown: Option<TabId>,
    pub anchor: Option<Anchor>,
    pending: Option<(TabId, u64)>,
    generation: u64,
    warm_until: Option<Instant>,
    /// Hidden by a click on this tab: stays hidden until the pointer leaves it.
    suppressed: Option<TabId>,
}

impl HoverState {
    pub fn enter(&mut self, tab: TabId, anchor: Anchor, delay: Duration, now: Instant) -> HoverAction {
        if self.suppressed == Some(tab) {
            return HoverAction::None;
        }
        self.suppressed = None;
        let warm = self.shown.is_some() || self.warm_until.is_some_and(|t| now < t);
        if warm || delay.is_zero() {
            self.pending = None;
            self.shown = Some(tab);
            self.anchor = Some(anchor);
            return HoverAction::Redraw;
        }
        self.generation += 1;
        self.pending = Some((tab, self.generation));
        self.anchor = Some(anchor);
        HoverAction::Wait(self.generation, delay)
    }

    pub fn leave(&mut self, tab: TabId, now: Instant) -> HoverAction {
        if self.suppressed == Some(tab) {
            self.suppressed = None;
        }
        if self.pending.is_some_and(|(t, _)| t == tab) {
            self.pending = None;
        }
        if self.shown == Some(tab) {
            self.shown = None;
            self.warm_until = Some(now + WARM);
            return HoverAction::Redraw;
        }
        HoverAction::None
    }

    pub fn elapsed(&mut self, generation: u64) -> HoverAction {
        match self.pending {
            Some((tab, g)) if g == generation => {
                self.pending = None;
                self.shown = Some(tab);
                HoverAction::Redraw
            }
            _ => HoverAction::None,
        }
    }

    /// A click, scroll, key press or menu: hide now, and don't reopen over `hovered`
    /// until the pointer leaves it.
    pub fn dismiss(&mut self, hovered: Option<TabId>) -> HoverAction {
        let was_open = self.shown.is_some() || self.pending.is_some();
        self.shown = None;
        self.pending = None;
        self.warm_until = None;
        self.suppressed = hovered;
        if was_open {
            HoverAction::Redraw
        } else {
            HoverAction::None
        }
    }
}

fn status_label(status: TabStatus) -> (String, u32) {
    match status {
        TabStatus::Idle => ("Idle".into(), theme::text::muted()),
        TabStatus::Running => ("Running".into(), theme::status::running()),
        TabStatus::Done => ("Exited 0".into(), theme::text::secondary()),
        TabStatus::Error { code } => (format!("Exited {code}"), theme::status::error_text()),
        TabStatus::Bell => ("Needs attention".into(), theme::status::bell()),
        TabStatus::NeedsYou => ("Needs you".into(), theme::status::bell()),
        TabStatus::Failed => ("Error".into(), theme::status::error_text()),
    }
}

fn ago(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..=59 => format!("{s} s"),
        60..=3599 => format!("{} min", s / 60),
        _ => format!("{} h {} min", s / 3600, (s % 3600) / 60),
    }
}

/// The tab's details, also given to screen readers as the row's description.
pub fn describe(ws: &Workspace, tab: TabId, cx: &gpui::App) -> String {
    let Some(t) = ws.session.tab(tab) else {
        return String::new();
    };
    let (status, _) = status_label(t.status);
    let group = t
        .group
        .and_then(|g| ws.session.group(g))
        .map(|g| format!(", group {}", g.name))
        .unwrap_or_default();
    let program = ws
        .terminal(tab)
        .and_then(|s| s.read(cx).foreground_program())
        .map(|p| format!(", running {p}"))
        .unwrap_or_default();
    format!("{status}{group}, folder {}{program}", display_path(&t.cwd))
}

/// The card, if one is showing and allowed. `side_width` is the sidebar or rail width.
pub fn render(ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) -> Option<AnyElement> {
    let settings = cx.global::<crate::settings::Settings>().tabs.clone();
    if !settings.hover_preview || ws.palette.is_some() || ws.tab_menu.is_some() || ws.group_menu.is_some() {
        return None;
    }
    let tab = ws.hover.shown?;
    let anchor = ws.hover.anchor?;
    let t = ws.session.tab(tab)?.clone();
    let title = display_title(&t);
    let (status_text, status_colour) = status_label(t.status);
    let group = t.group.and_then(|g| ws.session.group(g)).cloned();
    let terminal = ws.terminal(tab).cloned();

    if settings.preview_shows_output
        && let Some(session) = &terminal
        && let Some(lines) = session.read(cx).core().try_preview(OUTPUT_LINES, 60)
    {
        ws.hover_lines = (tab, lines);
    }
    let lines: Vec<PreviewLine> = if settings.preview_shows_output && ws.hover_lines.0 == tab {
        ws.hover_lines.1.clone()
    } else {
        Vec::new()
    };

    let program_line = terminal.as_ref().map(|s| {
        let s = s.read(cx);
        match (t.status, s.foreground_program()) {
            (TabStatus::Running, program) => {
                let since = ws
                    .running_since(tab)
                    .map(|t| format!(" · {}", ago(t.elapsed())))
                    .unwrap_or_default();
                format!("Running {}{since}", program.unwrap_or_else(|| "a command".into()))
            }
            (_, Some(program)) => format!("{program} in front"),
            _ => format!("Idle · last output {} ago", ago(s.last_output().elapsed())),
        }
    });
    let shown = ws.session.is_shown(tab);
    let hint = if shown {
        "On screen".to_owned()
    } else if ws.session.layout.shown.len() >= ws.session.max_shown {
        format!("{} tabs on screen", ws.session.layout.shown.len())
    } else {
        "⌘-click to show beside".to_owned()
    };

    crate::diagnostics::hover_drawn();
    // Keep the card inside the window, flipping or shifting near the edges.
    let viewport = window.viewport_size();
    let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
    let height = 96.0
        + if lines.is_empty() {
            0.0
        } else {
            12.0 + 15.0 * lines.len() as f32
        };
    let (left, top) = match anchor {
        Anchor::Beside { right_edge, y } => {
            let left = (right_edge + 8.0).min(vw - CARD_WIDTH - 8.0).max(8.0);
            (left, (y - 18.0).min(vh - height - 8.0).max(8.0))
        }
        Anchor::Below { x, bottom } => {
            let left = x.min(vw - CARD_WIDTH - 8.0).max(8.0);
            let below = bottom + 6.0;
            let top = if below + height > vh - 8.0 {
                (bottom - height - 40.0).max(8.0)
            } else {
                below
            };
            (left, top)
        }
    };
    let p = theme::palette();
    let output = (!lines.is_empty()).then(|| {
        div()
            .mt(px(4.))
            .p(px(8.))
            .rounded(px(6.))
            .bg(rgb(p.term_background))
            .font_family(theme::font::TERMINAL)
            .text_size(px(11.))
            .line_height(px(15.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .children(lines.into_iter().map(|line| {
                div().flex().whitespace_nowrap().overflow_hidden().children(
                    line.into_iter()
                        .map(|run| div().flex_none().text_color(rgb(run.fg)).child(run.text)),
                )
            }))
    });
    Some(
        div()
            .id("hover-card")
            .debug_selector(|| "hover-card".to_owned())
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(CARD_WIDTH))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .rounded(px(theme::radius::POPOVER - 2.))
            .bg(rgb(theme::bg::popover()))
            .border_1()
            .border_color(rgb(theme::border::popover()))
            .shadow_lg()
            .text_size(px(theme::size::UI_FONT))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .size(px(8.))
                            .flex_none()
                            .rounded_full()
                            .bg(rgb(status_colour)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::text::primary()))
                            .child(title),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(rgb(status_colour))
                            .child(status_text),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(theme::size::UI_FONT_SMALL + 1.))
                    .when_some(group, |d, g| {
                        d.child(
                            div()
                                .flex_none()
                                .px(px(6.))
                                .rounded(px(4.))
                                .bg(rgb(crate::status_bar::group_hex(g.color)))
                                .text_color(rgb(theme::GroupColorToken::CHIP_TEXT))
                                .font_weight(FontWeight::MEDIUM)
                                .child(SharedString::from(g.name)),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(theme::font::TERMINAL)
                            .text_color(rgb(theme::text::muted()))
                            .child(display_path(&t.cwd)),
                    ),
            )
            .children(output)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(theme::size::UI_FONT_SMALL + 1.))
                    .text_color(rgb(theme::text::muted()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(program_line.unwrap_or_default()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(rgb(theme::text::faint()))
                            .child(hint),
                    ),
            )
            .into_any_element(),
    )
}

/// The card's anchor for a sidebar row or rail tile under the pointer.
pub fn beside(right_edge: f32, window: &Window) -> Anchor {
    let y: Pixels = window.mouse_position().y;
    Anchor::Beside {
        right_edge,
        y: f32::from(y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: TabId = TabId(1);
    const B: TabId = TabId(2);
    const AT: Anchor = Anchor::Beside {
        right_edge: 280.0,
        y: 100.0,
    };
    const HALF: Duration = Duration::from_millis(500);

    #[test]
    fn opens_after_the_delay_and_closes_on_leave() {
        let t0 = Instant::now();
        let mut h = HoverState::default();
        let HoverAction::Wait(g, d) = h.enter(A, AT, HALF, t0) else {
            panic!("waits")
        };
        assert_eq!(d, HALF);
        assert_eq!(h.shown, None);
        assert_eq!(h.elapsed(g), HoverAction::Redraw);
        assert_eq!(h.shown, Some(A));
        assert_eq!(h.leave(A, t0), HoverAction::Redraw);
        assert_eq!(h.shown, None);
    }

    #[test]
    fn moving_between_tabs_switches_instantly() {
        let t0 = Instant::now();
        let mut h = HoverState::default();
        let HoverAction::Wait(g, _) = h.enter(A, AT, HALF, t0) else {
            panic!()
        };
        h.elapsed(g);
        h.leave(A, t0);
        assert_eq!(
            h.enter(B, AT, HALF, t0 + Duration::from_millis(50)),
            HoverAction::Redraw
        );
        assert_eq!(h.shown, Some(B), "no second delay");
        h.leave(B, t0);
        let late = t0 + WARM + Duration::from_millis(10);
        assert!(
            matches!(h.enter(A, AT, HALF, late), HoverAction::Wait(..)),
            "cold again after a pause"
        );
    }

    #[test]
    fn leaving_before_the_delay_cancels() {
        let t0 = Instant::now();
        let mut h = HoverState::default();
        let HoverAction::Wait(g, _) = h.enter(A, AT, HALF, t0) else {
            panic!()
        };
        h.leave(A, t0);
        assert_eq!(h.elapsed(g), HoverAction::None);
        assert_eq!(h.shown, None);
    }

    #[test]
    fn a_click_hides_until_the_pointer_leaves() {
        let t0 = Instant::now();
        let mut h = HoverState::default();
        h.enter(A, AT, Duration::ZERO, t0);
        assert_eq!(h.dismiss(Some(A)), HoverAction::Redraw);
        assert_eq!(
            h.enter(A, AT, Duration::ZERO, t0),
            HoverAction::None,
            "still over the clicked tab"
        );
        h.leave(A, t0);
        assert_eq!(h.enter(A, AT, Duration::ZERO, t0), HoverAction::Redraw);
    }

    #[test]
    fn instant_delay_opens_at_once() {
        let mut h = HoverState::default();
        assert_eq!(
            h.enter(A, AT, Duration::ZERO, Instant::now()),
            HoverAction::Redraw
        );
        assert_eq!(h.shown, Some(A));
    }
}
