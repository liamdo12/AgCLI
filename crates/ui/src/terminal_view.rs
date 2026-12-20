//! The interactive terminal panel: keyboard (including IME composition), mouse
//! selection and reporting, scrollback, copy/paste and resizing.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    Font, FontFeatures, FontStyle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollEvent, Subscription, Task, UTF16Selection, Window, div, prelude::*,
    px, rgb,
};
use term::TermSize;
use term::alacritty_terminal::grid::Scroll;
use term::alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use term::alacritty_terminal::selection::{Selection, SelectionType};
use term::alacritty_terminal::term::TermMode;
use term::input::{self, KeyInput, MouseAction, MouseInput};
use term::links::{self, LinkTarget};

use crate::settings::Settings;
use crate::terminal_element::TerminalElement;
use crate::terminal_session::{SessionEvent, TerminalSession};
use crate::{Copy, Paste, ScrollPageDown, ScrollPageUp, TERMINAL_KEY_CONTEXT};

/// Wait this long after the last layout change before resizing the PTY, so window
/// drags don't send a SIGWINCH storm.
const RESIZE_DEBOUNCE: Duration = Duration::from_millis(40);

/// Font and cell size used to lay out the grid.
#[derive(Clone, Debug, PartialEq)]
pub struct CellMetrics {
    pub font: Font,
    pub font_size: Pixels,
    pub cell_width: Pixels,
    pub line_height: Pixels,
    key: (String, u32, u32, bool, u32),
}

impl CellMetrics {
    pub fn font_for(&self, bold: bool, italic: bool) -> Font {
        let mut font = self.font.clone();
        if bold {
            font.weight = FontWeight::BOLD;
        }
        if italic {
            font.style = FontStyle::Italic;
        }
        font
    }
}

/// Where the grid was last painted, for mouse hit-testing and the IME candidate window.
#[derive(Clone, Copy, Debug)]
pub struct GridGeometry {
    pub origin: Point<Pixels>,
    pub cell_width: Pixels,
    pub line_height: Pixels,
    pub cols: usize,
    pub rows: usize,
    pub cursor_bounds: Option<Bounds<Pixels>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalViewEvent {
    /// The user pressed Enter in a tab whose shell has exited.
    RestartRequested,
    TitleChanged,
    /// The panel received keyboard focus (e.g. it was clicked).
    Focused,
    /// ⌘-click on `file:line[:column]`: open it at that line in the user's editor.
    OpenFileAtLine {
        path: std::path::PathBuf,
        line: u32,
        column: Option<u32>,
    },
}

/// Cells of the link under the pointer: viewport row and `start..end` columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HoveredLink {
    pub row: usize,
    pub start: usize,
    pub end: usize,
}

pub struct TerminalView {
    session: Entity<TerminalSession>,
    focus: FocusHandle,
    marked_text: Option<String>,
    metrics: Option<CellMetrics>,
    geometry: Option<GridGeometry>,
    scroll_lines_remainder: f32,
    selecting: bool,
    requested_size: Option<TermSize>,
    resize_task: Option<Task<()>>,
    /// Link under the pointer while ⌘ is held, underlined by the element.
    pub(crate) hovered_link: Option<HoveredLink>,
    /// What the last frame drew; reused when the grid is busy, and its terminal modes
    /// let key presses be encoded without waiting for the grid lock.
    pub(crate) last_snapshot: Option<std::rc::Rc<term::snapshot::GridSnapshot>>,
    focused: bool,
    /// False during the "off" half of a cursor blink.
    pub(crate) cursor_visible: bool,
    blink_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<TerminalViewEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TerminalView {
    pub fn new(session: Entity<TerminalSession>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe(&session, |_, _, event: &SessionEvent, cx| match event {
                SessionEvent::TitleChanged => cx.emit(TerminalViewEvent::TitleChanged),
                SessionEvent::Exited(_) => {
                    cx.emit(TerminalViewEvent::TitleChanged);
                    cx.notify();
                }
                SessionEvent::Bell
                | SessionEvent::StatusChanged(_)
                | SessionEvent::ProgramAttention(_)
                | SessionEvent::ClaudeChanged(_)
                | SessionEvent::Notification { .. } => {}
            }),
            cx.on_focus_in(&focus, window, |this, _, cx| this.focus_changed(true, cx)),
            cx.on_focus_out(&focus, window, |this, _, _, cx| this.focus_changed(false, cx)),
            cx.observe_global::<Settings>(|this, cx| {
                let focused = this.focused;
                this.update_blink(focused, cx);
            }),
        ];
        Self {
            session,
            focus,
            marked_text: None,
            metrics: None,
            geometry: None,
            scroll_lines_remainder: 0.0,
            selecting: false,
            requested_size: None,
            resize_task: None,
            hovered_link: None,
            last_snapshot: None,
            focused: false,
            cursor_visible: true,
            blink_task: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn session(&self) -> &Entity<TerminalSession> {
        &self.session
    }

    pub(crate) fn focus_handle_ref(&self) -> &FocusHandle {
        &self.focus
    }

    pub(crate) fn line_height(&self) -> Pixels {
        self.metrics
            .as_ref()
            .map_or(px(theme::size::TERMINAL_LINE_HEIGHT), |m| m.line_height)
    }

    pub(crate) fn marked_text(&self) -> Option<&str> {
        self.marked_text.as_deref()
    }

    pub(crate) fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// Font metrics for the current settings, measured once per font change.
    pub(crate) fn metrics(&mut self, window: &mut Window, cx: &App) -> CellMetrics {
        let fallback;
        let settings = match cx.try_global::<Settings>() {
            Some(s) => s,
            None => {
                fallback = Settings::default();
                &fallback
            }
        };
        let scale = window.scale_factor();
        let a = &settings.appearance;
        let key = (
            a.font_family.clone(),
            a.font_size.to_bits(),
            settings.line_height().to_bits(),
            a.ligatures,
            scale.to_bits(),
        );
        if let Some(metrics) = self.metrics.as_ref().filter(|m| m.key == key) {
            return metrics.clone();
        }
        let font = Font {
            family: a.font_family.clone().into(),
            features: if a.ligatures {
                FontFeatures::default()
            } else {
                FontFeatures::disable_ligatures()
            },
            fallbacks: None,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let font_size = px(a.font_size);
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&font);
        let advance = text_system
            .advance(font_id, font_size, 'm')
            .map(|s| f32::from(s.width))
            .unwrap_or(a.font_size * 0.6);
        // Snap to whole device pixels so cell edges never fall between pixels.
        let cell_width = px((advance * scale).round().max(1.0) / scale);
        let line_height = px((settings.line_height() * scale).round().max(1.0) / scale);
        let metrics = CellMetrics {
            font,
            font_size,
            cell_width,
            line_height,
            key,
        };
        self.metrics = Some(metrics.clone());
        metrics
    }

    pub(crate) fn set_geometry(&mut self, geometry: GridGeometry) {
        self.geometry = Some(geometry);
    }

    /// Called during layout. The first size is applied at once; later changes are debounced.
    pub(crate) fn request_resize(&mut self, size: TermSize, cx: &mut Context<Self>) {
        if self.requested_size == Some(size) {
            return;
        }
        let first = self.requested_size.is_none();
        self.requested_size = Some(size);
        if first {
            self.session.read(cx).resize(size);
            return;
        }
        self.resize_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RESIZE_DEBOUNCE).await;
            let _ = this.update(cx, |view, cx| {
                if let Some(size) = view.requested_size {
                    view.session.read(cx).resize(size);
                    cx.notify();
                }
            });
        }));
    }

    /// Terminal modes (cursor keys, bracketed paste, mouse). Taken from the last drawn
    /// frame when there is one, so typing never waits behind the parser.
    fn mode(&self, cx: &App) -> TermMode {
        match &self.last_snapshot {
            Some(snapshot) => snapshot.mode,
            None => *self.session.read(cx).core().term().lock().mode(),
        }
    }

    /// Sends typed bytes: jumps back to the live screen and clears the selection first.
    fn write_input(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        // The bytes go to the PTY first, so the key never waits for the grid lock.
        self.session.read(cx).write(bytes);
        if self.blink_task.is_some() {
            self.update_blink(true, cx);
        }
        let session = self.session.read(cx);
        {
            let mut term = session.core().term().lock();
            if term.grid().display_offset() != 0 {
                term.scroll_display(Scroll::Bottom);
            }
            term.selection = None;
        }
        cx.notify();
    }

    /// Starts or stops blinking: only the focused panel blinks, never with Reduce Motion
    /// on or the setting off. Each change shows the cursor and restarts the timer, so it
    /// stays visible while typing.
    fn update_blink(&mut self, focused: bool, cx: &mut Context<Self>) {
        self.focused = focused;
        self.cursor_visible = true;
        let blink = focused
            && !cx.reduce_motion()
            && cx
                .try_global::<Settings>()
                .is_some_and(|s| s.appearance.cursor_blink);
        self.blink_task = blink.then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(BLINK_INTERVAL).await;
                    if this
                        .update(cx, |view, cx| {
                            view.cursor_visible = !view.cursor_visible;
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
        });
        cx.notify();
    }

    fn focus_changed(&mut self, focused: bool, cx: &mut Context<Self>) {
        self.update_blink(focused, cx);
        if focused {
            cx.emit(TerminalViewEvent::Focused);
        }
        let session = self.session.read(cx);
        let mode = {
            let mut term = session.core().term().lock();
            term.is_focused = focused;
            *term.mode()
        };
        if let Some(bytes) = input::encode_focus(focused, mode) {
            session.write(bytes.to_vec());
        }
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_text.is_some() {
            return;
        }
        let keystroke = &event.keystroke;
        if self.session.read(cx).exit_code().is_some() {
            if keystroke.key == "enter" && !keystroke.modifiers.platform {
                cx.emit(TerminalViewEvent::RestartRequested);
                cx.stop_propagation();
            }
            return;
        }
        let fallback;
        let settings = match cx.try_global::<Settings>() {
            Some(s) => s,
            None => {
                fallback = Settings::default();
                &fallback
            }
        };
        let modifiers = keystroke.modifiers;
        // GPUI reports one `alt` flag; ask macOS which Option key is actually down.
        let (left, right) = if modifiers.alt {
            crate::macos::option_keys().unwrap_or((true, true))
        } else {
            (false, false)
        };
        let option_as_meta = settings.keyboard.option_as_meta.applies(left, right);
        // A held letter repeats like in other terminals, instead of opening the
        // macOS accent menu (the input system never sees the repeats).
        if event.is_held
            && !modifiers.platform
            && !modifiers.control
            && !option_as_meta
            && let Some(text) = keystroke
                .key_char
                .as_ref()
                .filter(|t| !t.chars().any(char::is_control))
        {
            self.write_input(text.as_bytes().to_vec(), cx);
            cx.stop_propagation();
            return;
        }
        let key = KeyInput {
            key: &keystroke.key,
            ctrl: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            cmd: modifiers.platform,
        };
        if let Some(bytes) = input::encode_key(&key, self.mode(cx), option_as_meta) {
            self.write_input(bytes, cx);
            cx.stop_propagation();
        }
    }

    fn copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        let text = self.session.read(cx).core().term().lock().selection_to_string();
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, _: &Paste, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let bytes = input::encode_paste(&text, self.mode(cx));
        self.write_input(bytes, cx);
    }

    fn scroll_page_up(&mut self, _: &ScrollPageUp, _window: &mut Window, cx: &mut Context<Self>) {
        self.session
            .read(cx)
            .core()
            .term()
            .lock()
            .scroll_display(Scroll::PageUp);
        cx.notify();
    }

    fn scroll_page_down(&mut self, _: &ScrollPageDown, _window: &mut Window, cx: &mut Context<Self>) {
        self.session
            .read(cx)
            .core()
            .term()
            .lock()
            .scroll_display(Scroll::PageDown);
        cx.notify();
    }

    /// Cell under `position`: viewport column and row, the grid point and which half.
    fn hit_test(
        &self,
        position: Point<Pixels>,
        display_offset: usize,
    ) -> Option<(usize, usize, GridPoint, Side)> {
        let g = self.geometry?;
        let rel_x = f32::from(position.x - g.origin.x).max(0.0);
        let rel_y = f32::from(position.y - g.origin.y).max(0.0);
        let cw = f32::from(g.cell_width);
        let col = ((rel_x / cw) as usize).min(g.cols.saturating_sub(1));
        let row = ((rel_y / f32::from(g.line_height)) as usize).min(g.rows.saturating_sub(1));
        let side = if rel_x - col as f32 * cw > cw / 2.0 {
            Side::Right
        } else {
            Side::Left
        };
        let point = GridPoint::new(Line(row as i32 - display_offset as i32), Column(col));
        Some((col, row, point, side))
    }

    fn report_mouse(
        &self,
        button: Option<input::MouseButton>,
        action: MouseAction,
        position: Point<Pixels>,
        m: gpui::Modifiers,
        cx: &App,
    ) -> bool {
        let session = self.session.read(cx);
        let mode = self.mode(cx);
        if !input::mouse_reporting(mode, m.shift) {
            return false;
        }
        let Some((col, line, _, _)) = self.hit_test(position, 0) else {
            return true;
        };
        let event = MouseInput {
            button,
            action,
            col,
            line,
            shift: m.shift,
            alt: m.alt,
            ctrl: m.control,
        };
        if let Some(bytes) = input::encode_mouse(event, mode) {
            session.write(bytes);
        }
        true
    }

    /// The URL or existing file path under the pointer, with its cells.
    fn link_under(&self, position: Point<Pixels>, cx: &App) -> Option<(HoveredLink, LinkTarget)> {
        let session = self.session.read(cx);
        let cwd = session.cwd().cloned();
        let term = session.core().term().lock();
        let (col, row, _, _) = self.hit_test(position, 0)?;
        // A hyperlink the program set (OSC 8) wins over what the text looks like.
        if let Some((start, end, target)) = links::hyperlink_at(&*term, row, col) {
            return Some((HoveredLink { row, start, end }, target));
        }
        let (text, columns) = links::row_text(&term, row);
        drop(term);
        let index = columns.iter().rposition(|c| *c <= col)?;
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let link = links::link_at(&text, index, cwd.as_deref(), home.as_deref(), &|p| p.exists())?;
        let start = *columns.get(link.start)?;
        let end = columns
            .get(link.end)
            .copied()
            .unwrap_or_else(|| columns.last().map_or(0, |c| c + 1));
        Some((HoveredLink { row, start, end }, link.target))
    }

    fn set_hovered_link(&mut self, link: Option<HoveredLink>, cx: &mut Context<Self>) {
        if self.hovered_link != link {
            self.hovered_link = link;
            cx.notify();
        }
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        // ⌘-click opens a URL in the browser, a `file:line` in the editor, or a file
        // with its default app.
        if event.button == MouseButton::Left
            && event.modifiers.platform
            && let Some((_, target)) = self.link_under(event.position, cx)
        {
            match target {
                LinkTarget::Url(url) => cx.open_url(&url),
                LinkTarget::Path {
                    path,
                    line: Some(line),
                    column,
                } => cx.emit(TerminalViewEvent::OpenFileAtLine { path, line, column }),
                LinkTarget::Path { path, .. } => cx.open_with_system(&path),
            }
            return;
        }
        let button = match event.button {
            MouseButton::Left => input::MouseButton::Left,
            MouseButton::Middle => input::MouseButton::Middle,
            MouseButton::Right => input::MouseButton::Right,
            _ => return,
        };
        if self.report_mouse(
            Some(button),
            MouseAction::Press,
            event.position,
            event.modifiers,
            cx,
        ) {
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }
        let session = self.session.read(cx);
        let mut term = session.core().term().lock();
        let offset = term.grid().display_offset();
        if let Some((_, _, point, side)) = self.hit_test(event.position, offset) {
            let kind = match event.click_count {
                0 | 1 => SelectionType::Simple,
                2 => SelectionType::Semantic,
                _ => SelectionType::Lines,
            };
            term.selection = Some(Selection::new(kind, point, side));
            drop(term);
            self.selecting = true;
            cx.notify();
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let hovered = event
            .modifiers
            .platform
            .then(|| self.link_under(event.position, cx))
            .flatten()
            .map(|(l, _)| l);
        self.set_hovered_link(hovered, cx);
        let button = event.pressed_button.and_then(|b| match b {
            MouseButton::Left => Some(input::MouseButton::Left),
            MouseButton::Middle => Some(input::MouseButton::Middle),
            MouseButton::Right => Some(input::MouseButton::Right),
            _ => None,
        });
        if !self.selecting
            && self.report_mouse(button, MouseAction::Motion, event.position, event.modifiers, cx)
        {
            return;
        }
        if !self.selecting || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let session = self.session.read(cx);
        let mut term = session.core().term().lock();
        let offset = term.grid().display_offset();
        if let Some((_, _, point, side)) = self.hit_test(event.position, offset)
            && let Some(selection) = term.selection.as_mut()
        {
            selection.update(point, side);
            drop(term);
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.selecting = false;
            let session = self.session.read(cx);
            let mut term = session.core().term().lock();
            if term.selection.as_ref().is_some_and(|s| s.is_empty()) {
                term.selection = None;
            }
            drop(term);
            cx.notify();
            return;
        }
        let button = match event.button {
            MouseButton::Left => input::MouseButton::Left,
            MouseButton::Middle => input::MouseButton::Middle,
            MouseButton::Right => input::MouseButton::Right,
            _ => return,
        };
        self.report_mouse(
            Some(button),
            MouseAction::Release,
            event.position,
            event.modifiers,
            cx,
        );
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = self.geometry else { return };
        let delta = event.delta.pixel_delta(g.line_height).y;
        self.scroll_lines_remainder += f32::from(delta) / f32::from(g.line_height);
        let lines = self.scroll_lines_remainder.trunc() as i32;
        if lines == 0 {
            return;
        }
        self.scroll_lines_remainder -= lines as f32;
        let mode = self.mode(cx);
        let up = lines > 0;
        if input::mouse_reporting(mode, event.modifiers.shift) {
            let button = if up {
                input::MouseButton::WheelUp
            } else {
                input::MouseButton::WheelDown
            };
            for _ in 0..lines.unsigned_abs().min(10) {
                self.report_mouse(
                    Some(button),
                    MouseAction::Press,
                    event.position,
                    event.modifiers,
                    cx,
                );
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            // Full-screen programs without mouse support (less, man) get arrow keys.
            let arrow = KeyInput {
                key: if up { "up" } else { "down" },
                ..Default::default()
            };
            if let Some(bytes) = input::encode_key(&arrow, mode, false) {
                let repeated = bytes.repeat(lines.unsigned_abs() as usize);
                self.session.read(cx).write(repeated);
            }
        } else {
            self.session
                .read(cx)
                .core()
                .term()
                .lock()
                .scroll_display(Scroll::Delta(lines));
            cx.notify();
        }
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let marked = self.marked_text.as_ref()?;
        let utf16: Vec<u16> = marked.encode_utf16().collect();
        let end = range.end.min(utf16.len());
        let start = range.start.min(end);
        *actual = Some(start..end);
        String::from_utf16(&utf16[start..end]).ok()
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let len = self.marked_text.as_ref().map_or(0, |m| m.encode_utf16().count());
        Some(UTF16Selection {
            range: len..len,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_text.as_ref().map(|m| 0..m.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked_text = None;
        cx.notify();
    }

    /// Committed text (plain typing, Option-composed characters, finished IME input).
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = None;
        if !text.is_empty() && self.session.read(cx).exit_code().is_none() {
            self.write_input(text.as_bytes().to_vec(), cx);
        }
        cx.notify();
    }

    /// Text being composed (Telex, Japanese…): shown at the cursor, not sent yet.
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = (!text.is_empty()).then(|| text.to_owned());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.geometry.and_then(|g| g.cursor_bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    fn set_selected_text_range(&mut self, _: Range<usize>, _: &mut Window, _: &mut Context<Self>) {}

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.marked_text.as_ref().map_or(0, |m| m.encode_utf16().count()))
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = crate::diagnostics::span("terminal_view_render");
        let exited = self.session.read(cx).exit_code();
        div()
            .id("terminal")
            .key_context(TERMINAL_KEY_CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .bg(rgb(theme::terminal::background()))
            .cursor(gpui::CursorStyle::IBeam)
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::scroll_page_up))
            .on_action(cx.listener(Self::scroll_page_down))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_mouse_up))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_modifiers_changed(cx.listener(|this, e: &gpui::ModifiersChangedEvent, _, cx| {
                if !e.modifiers.platform {
                    this.set_hovered_link(None, cx);
                }
            }))
            .child(TerminalElement::new(cx.entity()))
            .when_some(exited, |this, code| {
                let message = match code {
                    Some(code) => format!("Process exited with code {code}. Press Enter to restart."),
                    None => "Process exited. Press Enter to restart.".to_owned(),
                };
                this.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .px(px(12.))
                        .py(px(6.))
                        .bg(rgb(theme::bg::chrome()))
                        .border_t_1()
                        .border_color(rgb(theme::border::divider()))
                        .font_family(theme::font::UI)
                        .text_size(px(theme::size::UI_FONT))
                        .text_color(rgb(if code == Some(0) {
                            theme::text::secondary()
                        } else {
                            theme::status::error_text()
                        }))
                        .child(message),
                )
            })
    }
}

/// Half a blink period, like macOS text fields.
const BLINK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(530);

/// Grid size that fits `bounds` with the given cell metrics.
pub(crate) fn grid_size(bounds: Bounds<Pixels>, metrics: &CellMetrics) -> (usize, usize) {
    let cols = (f32::from(bounds.size.width) / f32::from(metrics.cell_width))
        .floor()
        .max(2.0) as usize;
    let rows = (f32::from(bounds.size.height) / f32::from(metrics.line_height))
        .floor()
        .max(1.0) as usize;
    (cols, rows)
}
