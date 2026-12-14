//! Panel geometry for 1–4 tabs on screen, and the layout commands
//! (show beside, hide from screen, move focus, resize splits).

use crate::command::{Effect, ModelError};
use crate::ids::TabId;
use crate::session::{Session, SplitRatios};

/// A rectangle in the unit square (the tab area is 1 × 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// Panel rectangles in slot order for `count` shown tabs:
/// 1 = full; 2 = two columns; 3 = left full height, right split top/bottom;
/// 4 = 2×2 (slots in reading order: top-left, top-right, bottom-left, bottom-right).
pub fn panel_rects(count: usize, r: SplitRatios) -> Vec<Rect> {
    let c = r.columns;
    match count {
        0 => Vec::new(),
        1 => vec![Rect::new(0.0, 0.0, 1.0, 1.0)],
        2 => vec![Rect::new(0.0, 0.0, c, 1.0), Rect::new(c, 0.0, 1.0 - c, 1.0)],
        3 => vec![
            Rect::new(0.0, 0.0, c, 1.0),
            Rect::new(c, 0.0, 1.0 - c, r.right_rows),
            Rect::new(c, r.right_rows, 1.0 - c, 1.0 - r.right_rows),
        ],
        _ => vec![
            Rect::new(0.0, 0.0, c, r.left_rows),
            Rect::new(c, 0.0, 1.0 - c, r.right_rows),
            Rect::new(0.0, r.left_rows, c, 1.0 - r.left_rows),
            Rect::new(c, r.right_rows, 1.0 - c, 1.0 - r.right_rows),
        ],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Session {
    /// Shows `tab` (or the first hidden tab after the focused one in sidebar order)
    /// in a new panel and focuses it. Does nothing when 4 tabs are already shown or
    /// every tab is on screen; an already shown tab is just focused.
    pub(crate) fn show_beside(&mut self, tab: Option<TabId>) -> Result<Vec<Effect>, ModelError> {
        let tab = match tab {
            Some(t) => {
                self.tab(t).ok_or(ModelError::UnknownTab(t))?;
                if self.is_shown(t) {
                    if self.layout.focused == t {
                        return Ok(Vec::new());
                    }
                    self.layout.focused = t;
                    return Ok(vec![Effect::Persist]);
                }
                t
            }
            None => match self.next_hidden_tab() {
                Some(t) => t,
                None => return Ok(Vec::new()),
            },
        };
        if self.layout.shown.len() >= self.max_shown {
            return Ok(Vec::new());
        }
        let slot = self
            .layout
            .shown
            .iter()
            .position(|t| *t == self.layout.focused)
            .map_or(0, |i| i + 1);
        self.layout.shown.insert(slot.min(self.layout.shown.len()), tab);
        self.layout.focused = tab;
        self.clear_bell_of(tab);
        Ok(vec![Effect::Persist])
    }

    /// First tab not on screen, searching forward (wrapping) from the focused tab.
    pub fn next_hidden_tab(&self) -> Option<TabId> {
        let start = self.tab_index(self.layout.focused).unwrap_or(0);
        let n = self.tabs.len();
        (1..=n)
            .map(|i| self.tabs[(start + i) % n].id)
            .find(|t| !self.is_shown(*t))
    }

    /// True if "show beside" would add a panel.
    pub fn can_show_beside(&self) -> bool {
        self.layout.shown.len() < self.max_shown && self.next_hidden_tab().is_some()
    }

    /// Takes a tab off the screen (its process keeps running). The last panel
    /// cannot be hidden.
    pub(crate) fn hide_from_screen(&mut self, tab: TabId) -> Result<Vec<Effect>, ModelError> {
        self.tab(tab).ok_or(ModelError::UnknownTab(tab))?;
        let Some(slot) = self.layout.shown.iter().position(|t| *t == tab) else {
            return Ok(Vec::new());
        };
        if self.layout.shown.len() == 1 {
            return Ok(Vec::new());
        }
        self.layout.shown.remove(slot);
        if self.layout.focused == tab {
            self.layout.focused = self.layout.shown[slot.min(self.layout.shown.len() - 1)];
            self.clear_bell_of(self.layout.focused);
        }
        Ok(vec![Effect::Persist])
    }

    /// Moves focus to the nearest panel in `direction` (by panel centres).
    pub(crate) fn focus_direction(&mut self, direction: Direction) -> Vec<Effect> {
        let rects = panel_rects(self.layout.shown.len(), self.layout.ratios);
        let Some(from) = self.layout.shown.iter().position(|t| *t == self.layout.focused) else {
            return Vec::new();
        };
        let (fx, fy) = rects[from].center();
        let best = rects
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != from)
            .filter_map(|(i, r)| {
                let (x, y) = r.center();
                let (dx, dy) = (x - fx, y - fy);
                let (along, across) = match direction {
                    Direction::Left => (-dx, dy),
                    Direction::Right => (dx, dy),
                    Direction::Up => (-dy, dx),
                    Direction::Down => (dy, dx),
                };
                (along > 1e-4).then_some((i, along + across.abs() * 2.0))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match best {
            Some((i, _)) => {
                self.layout.focused = self.layout.shown[i];
                self.clear_bell_of(self.layout.focused);
                vec![Effect::Persist]
            }
            None => Vec::new(),
        }
    }

    pub(crate) fn set_ratios(&mut self, ratios: SplitRatios) -> Vec<Effect> {
        let ratios = ratios.clamped();
        if ratios == self.layout.ratios {
            return Vec::new();
        }
        self.layout.ratios = ratios;
        vec![Effect::Persist]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::ids::IdGen;
    use crate::session::TabStatus;

    fn session(n: usize) -> (Session, IdGen, Vec<TabId>) {
        let mut ids = IdGen::default();
        let mut s = Session::new(&mut ids, "/".into());
        for _ in 1..n {
            s.apply(
                Command::NewTab {
                    group: None,
                    cwd: "/".into(),
                    after: None,
                },
                &mut ids,
            )
            .unwrap();
        }
        let first = s.tabs[0].id;
        s.apply(Command::Activate(first), &mut ids).unwrap();
        let t = s.tabs.iter().map(|t| t.id).collect();
        (s, ids, t)
    }

    fn area(rects: &[Rect]) -> f32 {
        rects.iter().map(|r| r.w * r.h).sum()
    }

    #[test]
    fn rects_tile_the_whole_area() {
        let r = SplitRatios {
            columns: 0.3,
            left_rows: 0.6,
            right_rows: 0.4,
        };
        for n in 1..=4 {
            let rects = panel_rects(n, r);
            assert_eq!(rects.len(), n);
            assert!((area(&rects) - 1.0).abs() < 1e-5, "{n} panels cover the area");
        }
        let three = panel_rects(3, r);
        assert_eq!(
            three[0],
            Rect::new(0.0, 0.0, 0.3, 1.0),
            "left panel is full height"
        );
        assert_eq!(three[1].h, 0.4);
        let four = panel_rects(4, SplitRatios::default());
        assert_eq!(four[3], Rect::new(0.5, 0.5, 0.5, 0.5), "slot 4 is bottom-right");
    }

    #[test]
    fn show_beside_adds_next_hidden_tab_after_focused_and_focuses_it() {
        let (mut s, mut ids, t) = session(5);
        s.apply(Command::ShowBeside(None), &mut ids).unwrap();
        assert_eq!(s.layout.shown, vec![t[0], t[1]]);
        assert_eq!(s.layout.focused, t[1]);
        s.apply(Command::ShowBeside(Some(t[4])), &mut ids).unwrap();
        assert_eq!(
            s.layout.shown,
            vec![t[0], t[1], t[4]],
            "inserted after the focused slot"
        );
        assert_eq!(s.layout.focused, t[4]);
    }

    #[test]
    fn a_fifth_tab_can_never_be_shown() {
        let (mut s, mut ids, t) = session(6);
        for _ in 0..3 {
            s.apply(Command::ShowBeside(None), &mut ids).unwrap();
        }
        assert_eq!(s.layout.shown.len(), 4);
        assert!(!s.can_show_beside());
        let before = s.layout.clone();
        assert!(s.apply(Command::ShowBeside(None), &mut ids).unwrap().is_empty());
        assert!(
            s.apply(Command::ShowBeside(Some(t[5])), &mut ids)
                .unwrap()
                .is_empty()
        );
        assert_eq!(s.layout, before);
        assert_eq!(s.check(), Ok(()));
    }

    #[test]
    fn show_beside_an_already_shown_tab_focuses_it() {
        let (mut s, mut ids, t) = session(3);
        s.apply(Command::ShowBeside(None), &mut ids).unwrap();
        s.apply(Command::ShowBeside(Some(t[0])), &mut ids).unwrap();
        assert_eq!(s.layout.shown, vec![t[0], t[1]]);
        assert_eq!(s.layout.focused, t[0]);
    }

    #[test]
    fn show_beside_does_nothing_when_every_tab_is_shown() {
        let (mut s, mut ids, _) = session(2);
        s.apply(Command::ShowBeside(None), &mut ids).unwrap();
        assert!(s.next_hidden_tab().is_none());
        assert!(s.apply(Command::ShowBeside(None), &mut ids).unwrap().is_empty());
    }

    #[test]
    fn hide_keeps_the_tab_and_refocuses_a_neighbour() {
        let (mut s, mut ids, t) = session(3);
        s.apply(Command::ShowBeside(None), &mut ids).unwrap();
        s.apply(Command::ShowBeside(None), &mut ids).unwrap();
        assert_eq!(s.layout.shown, vec![t[0], t[1], t[2]]);
        let effects = s.apply(Command::HideFromScreen(t[2]), &mut ids).unwrap();
        assert!(
            !effects.contains(&Effect::KillTab(t[2])),
            "hiding never kills the process"
        );
        assert_eq!(s.layout.shown, vec![t[0], t[1]]);
        assert_eq!(s.layout.focused, t[1]);
        assert!(s.tab(t[2]).is_some());
    }

    #[test]
    fn the_last_panel_cannot_be_hidden() {
        let (mut s, mut ids, t) = session(2);
        assert!(
            s.apply(Command::HideFromScreen(t[0]), &mut ids)
                .unwrap()
                .is_empty()
        );
        assert_eq!(s.layout.shown, vec![t[0]]);
    }

    #[test]
    fn clicking_a_hidden_tab_replaces_only_the_focused_panel() {
        let (mut s, mut ids, t) = session(4);
        s.apply(Command::ShowBeside(None), &mut ids).unwrap();
        s.apply(Command::Activate(t[0]), &mut ids).unwrap();
        s.apply(Command::Activate(t[3]), &mut ids).unwrap();
        assert_eq!(s.layout.shown, vec![t[3], t[1]], "count stays at two");
        assert_eq!(s.layout.focused, t[3]);
    }

    #[test]
    fn showing_a_belling_tab_clears_its_bell() {
        let (mut s, mut ids, t) = session(3);
        s.apply(Command::Bell(t[2]), &mut ids).unwrap();
        s.apply(Command::ShowBeside(Some(t[2])), &mut ids).unwrap();
        assert_eq!(s.tab(t[2]).unwrap().status, TabStatus::Idle);
    }

    #[test]
    fn focus_moves_by_direction_in_each_layout() {
        let (mut s, mut ids, t) = session(4);
        for _ in 0..3 {
            s.apply(Command::ShowBeside(None), &mut ids).unwrap();
        }
        // Slots in reading order: t0 TL, t1 TR?  Insert order puts each new tab after the focused one.
        let shown = s.layout.shown.clone();
        assert_eq!(shown, vec![t[0], t[1], t[2], t[3]]);
        s.apply(Command::Activate(t[0]), &mut ids).unwrap();
        s.apply(Command::FocusDirection(Direction::Right), &mut ids)
            .unwrap();
        assert_eq!(s.layout.focused, t[1]);
        s.apply(Command::FocusDirection(Direction::Down), &mut ids)
            .unwrap();
        assert_eq!(s.layout.focused, t[3]);
        s.apply(Command::FocusDirection(Direction::Left), &mut ids)
            .unwrap();
        assert_eq!(s.layout.focused, t[2]);
        s.apply(Command::FocusDirection(Direction::Up), &mut ids).unwrap();
        assert_eq!(s.layout.focused, t[0]);
        assert!(
            s.apply(Command::FocusDirection(Direction::Up), &mut ids)
                .unwrap()
                .is_empty(),
            "edge: no move"
        );
        // Three panels: from the full-height left panel, Right goes to the top-right one.
        s.apply(Command::HideFromScreen(t[3]), &mut ids).unwrap();
        s.apply(Command::Activate(t[0]), &mut ids).unwrap();
        s.apply(Command::FocusDirection(Direction::Right), &mut ids)
            .unwrap();
        assert_eq!(s.layout.focused, t[1]);
    }

    #[test]
    fn ratios_are_clamped_and_saved() {
        let (mut s, mut ids, _) = session(2);
        let effects = s
            .apply(
                Command::SetRatios(SplitRatios {
                    columns: 0.01,
                    left_rows: 0.5,
                    right_rows: 2.0,
                }),
                &mut ids,
            )
            .unwrap();
        assert_eq!(effects, vec![Effect::Persist]);
        assert_eq!(s.layout.ratios.columns, SplitRatios::MIN);
        assert_eq!(s.layout.ratios.right_rows, SplitRatios::MAX);
    }

    /// Random layout commands never break an invariant (cap of 4 included).
    #[test]
    fn random_layout_commands_keep_invariants() {
        let mut seed: u64 = 0xBEEF;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let (mut s, mut ids, _) = session(3);
        for _ in 0..5_000 {
            let tab = |s: &Session, i: usize| s.tabs[i % s.tabs.len()].id;
            let command = match next(8) {
                0 => Command::NewTab {
                    group: None,
                    cwd: "/".into(),
                    after: None,
                },
                1 => Command::CloseTab(tab(&s, next(64))),
                2 => Command::Activate(tab(&s, next(64))),
                3 => Command::ShowBeside(None),
                4 => Command::ShowBeside(Some(tab(&s, next(64)))),
                5 => Command::HideFromScreen(tab(&s, next(64))),
                6 => Command::FocusDirection(
                    [Direction::Left, Direction::Right, Direction::Up, Direction::Down][next(4)],
                ),
                _ => Command::NewGroup {
                    tabs: vec![tab(&s, next(64))],
                    cwd: "/".into(),
                },
            };
            let effects = s.apply(command.clone(), &mut ids).unwrap();
            if effects.contains(&Effect::CloseWindow) {
                continue;
            }
            assert_eq!(s.check(), Ok(()), "after {command:?}");
            assert!(s.layout.shown.len() <= crate::MAX_SHOWN);
        }
    }
}
