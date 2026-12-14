//! Paints the terminal grid. Each frame takes a snapshot of the visible rows while
//! the grid is locked, then lays out and paints from the snapshot:
//! merged background rectangles, one shaped text run per stretch of same-style cells,
//! box-drawing rectangles, the cursor and the IME preedit text.

use gpui::{
    App, BorderStyle, Bounds, Element, ElementId, ElementInputHandler, Entity, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, Pixels, Point, ShapedLine, SharedString, StrikethroughStyle, Style,
    TextAlign, TextRun, UnderlineStyle, Window, fill, point, px, quad, relative, rgb, size,
    transparent_black,
};
use term::TermSize;
use term::snapshot::{CellStyle, CursorKind, GridSnapshot, SnapshotCell};

use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::box_drawing;
use crate::diagnostics;
use crate::terminal_view::{CellMetrics, GridGeometry, TerminalView, grid_size};
use term::TerminalTerm;
use term::alacritty_terminal::sync::FairMutex;

/// Space between the panel edge and the grid.
const PADDING_X: f32 = 8.0;
const PADDING_Y: f32 = 4.0;

pub struct TerminalElement {
    view: Entity<TerminalView>,
}

impl TerminalElement {
    pub fn new(view: Entity<TerminalView>) -> Self {
        Self { view }
    }
}

struct PositionedLine {
    origin: Point<Pixels>,
    line: ShapedLine,
}

pub struct PaintState {
    background: u32,
    background_rects: Vec<(Bounds<Pixels>, u32)>,
    lines: Vec<PositionedLine>,
    box_rects: Vec<(Bounds<Pixels>, Hsla)>,
    cursor: Option<CursorPaint>,
    preedit: Option<(Bounds<Pixels>, PositionedLine)>,
}

struct CursorPaint {
    bounds: Bounds<Pixels>,
    kind: CursorKind,
    focused: bool,
    color: u32,
    /// The character under a block cursor, re-drawn in the background colour.
    text: Option<PositionedLine>,
}

fn hsla(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn text_run(metrics: &CellMetrics, len: usize, fg: u32, style: CellStyle) -> TextRun {
    let color = hsla(fg);
    TextRun {
        len,
        font: metrics.font_for(style.bold, style.italic),
        color,
        background_color: None,
        underline: (style.underline || style.undercurl).then_some(UnderlineStyle {
            color: Some(color),
            thickness: px(1.0),
            wavy: style.undercurl,
        }),
        strikethrough: style.strikethrough.then_some(StrikethroughStyle {
            color: Some(color),
            thickness: px(1.0),
        }),
    }
}

fn shape(window: &mut Window, metrics: &CellMetrics, text: String, fg: u32, style: CellStyle) -> ShapedLine {
    let run = text_run(metrics, text.len(), fg, style);
    window.text_system().shape_line(
        SharedString::from(text),
        metrics.font_size,
        &[run],
        Some(metrics.cell_width),
    )
}

/// Builds everything that will be painted for one frame.
fn layout(
    snapshot: &GridSnapshot,
    origin: Point<Pixels>,
    metrics: &CellMetrics,
    focused: bool,
    marked_text: Option<&str>,
    window: &mut Window,
) -> PaintState {
    let cw = metrics.cell_width;
    let lh = metrics.line_height;
    let cell_bounds = |row: usize, col: usize, width: usize| {
        Bounds::new(
            point(origin.x + cw * col as f32, origin.y + lh * row as f32),
            size(cw * width as f32, lh),
        )
    };

    let mut background_rects = Vec::new();
    let mut lines = Vec::new();
    let mut box_rects = Vec::new();

    for (row, cells) in snapshot.lines.iter().enumerate() {
        // Backgrounds: merge neighbouring cells with the same colour.
        let mut current: Option<(usize, usize, u32)> = None; // start col, end col, colour
        for cell in cells {
            let width = if cell.wide { 2 } else { 1 };
            let col = cell.col as usize;
            match (cell.bg, current) {
                (Some(bg), Some((start, end, colour))) if colour == bg && end == col => {
                    current = Some((start, col + width, colour));
                }
                (bg, cur) => {
                    if let Some((start, end, colour)) = cur {
                        background_rects.push((cell_bounds(row, start, end - start), colour));
                    }
                    current = bg.map(|bg| (col, col + width, bg));
                }
            }
        }
        if let Some((start, end, colour)) = current {
            background_rects.push((cell_bounds(row, start, end - start), colour));
        }

        // Text: one run per stretch of neighbouring cells with the same colour and style.
        let mut run: Option<(usize, usize, u32, CellStyle, String)> = None; // start, next col, fg, style, text
        let flush = |run: &mut Option<(usize, usize, u32, CellStyle, String)>,
                     lines: &mut Vec<PositionedLine>,
                     window: &mut Window| {
            if let Some((start, _, fg, style, text)) = run.take()
                && (!text.trim_end().is_empty() || run_is_decorated(&style))
            {
                let line = shape(window, metrics, text, fg, style);
                lines.push(PositionedLine {
                    origin: cell_bounds(row, start, 1).origin,
                    line,
                });
            }
        };
        for cell in cells {
            let col = cell.col as usize;
            let mut chars = cell.text.chars();
            let first = chars.next().unwrap_or(' ');
            if chars.next().is_none()
                && let Some(rects) = box_drawing::rects(first, cell_bounds(row, col, 1))
            {
                flush(&mut run, &mut lines, window);
                let colour = hsla(cell.fg);
                box_rects.extend(rects.into_iter().map(|r| (r.bounds, colour.opacity(r.alpha))));
                continue;
            }
            let joinable = !cell.wide
                && run.as_ref().is_some_and(|(_, next, fg, style, _)| {
                    *next == col && *fg == cell.fg && *style == cell.style
                });
            if joinable {
                if let Some((_, next, _, _, text)) = run.as_mut() {
                    text.push_str(&cell.text);
                    *next = col + 1;
                }
            } else {
                flush(&mut run, &mut lines, window);
                run = Some((
                    col,
                    col + if cell.wide { 2 } else { 1 },
                    cell.fg,
                    cell.style,
                    cell.text.clone(),
                ));
                if cell.wide {
                    flush(&mut run, &mut lines, window);
                }
            }
        }
        flush(&mut run, &mut lines, window);
    }

    let cursor_cell = |line: u16, col: u16| -> Option<&SnapshotCell> {
        snapshot.lines.get(line as usize)?.iter().find(|c| c.col == col)
    };

    let mut cursor = None;
    let mut preedit = None;
    if let Some(c) = snapshot.cursor {
        let bounds = cell_bounds(c.line as usize, c.col as usize, if c.wide { 2 } else { 1 });
        if let Some(text) = marked_text {
            // Composition is shown inline at the cursor, underlined, instead of the cursor.
            let style = CellStyle {
                underline: true,
                ..CellStyle::default()
            };
            let line = shape(
                window,
                metrics,
                text.to_owned(),
                theme::terminal::foreground(),
                style,
            );
            let width = line.width.max(cw);
            preedit = Some((
                Bounds::new(bounds.origin, size(width, lh)),
                PositionedLine {
                    origin: bounds.origin,
                    line,
                },
            ));
        } else {
            let text = (focused && c.kind == CursorKind::Block)
                .then(|| cursor_cell(c.line, c.col))
                .flatten()
                .filter(|cell| !cell.text.trim().is_empty())
                .map(|cell| PositionedLine {
                    origin: bounds.origin,
                    line: shape(window, metrics, cell.text.clone(), c.text_color, cell.style),
                });
            cursor = Some(CursorPaint {
                bounds,
                kind: c.kind,
                focused,
                color: snapshot.cursor_color,
                text,
            });
        }
    }

    PaintState {
        background: snapshot.background,
        background_rects,
        lines,
        box_rects,
        cursor,
        preedit,
    }
}

fn run_is_decorated(style: &CellStyle) -> bool {
    style.underline || style.undercurl || style.strikethrough
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = PaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> PaintState {
        let inner = Bounds::new(
            point(bounds.origin.x + px(PADDING_X), bounds.origin.y + px(PADDING_Y)),
            size(
                bounds.size.width - px(PADDING_X * 2.0),
                bounds.size.height - px(PADDING_Y * 2.0),
            ),
        );
        let (metrics, focused, marked, cursor_visible) = self.view.update(cx, |view, cx| {
            (
                view.metrics(window, cx),
                view.is_focused(window),
                view.marked_text().map(str::to_owned),
                view.cursor_visible,
            )
        });
        let (cols, rows) = grid_size(inner, &metrics);
        let term_size = TermSize::new(
            cols as u16,
            rows as u16,
            f32::from(metrics.cell_width).round() as u16,
            f32::from(metrics.line_height).round() as u16,
        );
        self.view
            .update(cx, |view, cx| view.request_resize(term_size, cx));

        let probe = diagnostics::panel_begin();
        let _span = diagnostics::span("panel_prepaint");
        let (snapshot, fresh) = {
            let view = self.view.read(cx);
            let session = view.session().read(cx);
            match lock_briefly(session.core().term()) {
                Some(term) => (Rc::new(GridSnapshot::capture(&term)), true),
                // The grid is busy (a reflow): draw the last frame again and retry next frame.
                None => (view.last_snapshot.clone().unwrap_or_default(), false),
            }
        };
        if !fresh {
            window.request_animation_frame();
        }
        diagnostics::check_paint(|marker| {
            snapshot
                .lines
                .iter()
                .flatten()
                .filter(|cell| cell.text.starts_with(marker))
                .count()
        });
        let dirty_rows = if probe.is_some() {
            changed_rows(self.view.read(cx).last_snapshot.as_deref(), &snapshot)
        } else {
            0
        };
        let mut state = layout(
            &snapshot,
            inner.origin,
            &metrics,
            focused,
            marked.as_deref(),
            window,
        );
        // The "off" half of a blink: no cursor (the IME text still shows).
        if focused && !cursor_visible && state.preedit.is_none() {
            state.cursor = None;
        }
        // Underline the link under the pointer while ⌘ is held.
        if let Some(link) = self.view.read(cx).hovered_link {
            let y = inner.origin.y + metrics.line_height * (link.row + 1) as f32 - px(2.);
            let x = inner.origin.x + metrics.cell_width * link.start as f32;
            let w = metrics.cell_width * link.end.saturating_sub(link.start) as f32;
            state.box_rects.push((
                Bounds::new(point(x, y), size(w, px(1.))),
                rgb(theme::GroupColorToken::Blue.hex()).into(),
            ));
        }
        let cursor_bounds = state
            .preedit
            .as_ref()
            .map(|(b, _)| *b)
            .or_else(|| state.cursor.as_ref().map(|c| c.bounds));
        self.view.update(cx, |view, _| {
            view.last_snapshot = Some(snapshot.clone());
            view.set_geometry(GridGeometry {
                origin: inner.origin,
                cell_width: metrics.cell_width,
                line_height: metrics.line_height,
                cols: snapshot.cols as usize,
                rows: snapshot.rows as usize,
                cursor_bounds,
            })
        });
        diagnostics::panel_end(probe, dirty_rows);
        state
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut PaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let probe = diagnostics::panel_begin();
        let _span = diagnostics::span("panel_paint");
        let focus = self.view.read(cx).focus_handle_ref().clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.view.clone()), cx);

        window.paint_quad(fill(bounds, rgb(state.background)));
        for (rect, colour) in &state.background_rects {
            window.paint_quad(fill(*rect, rgb(*colour)));
        }
        let line_height = self.view.read(cx).line_height();
        for positioned in &state.lines {
            let _ = positioned
                .line
                .paint(positioned.origin, line_height, TextAlign::Left, None, window, cx);
        }
        for (rect, colour) in &state.box_rects {
            window.paint_quad(fill(*rect, *colour));
        }
        if let Some(cursor) = &state.cursor {
            let colour = rgb(cursor.color);
            let b = cursor.bounds;
            if !cursor.focused {
                window.paint_quad(quad(
                    b,
                    px(0.),
                    transparent_black(),
                    px(1.),
                    colour,
                    BorderStyle::Solid,
                ));
            } else {
                match cursor.kind {
                    CursorKind::Block => {
                        window.paint_quad(fill(b, colour));
                        if let Some(text) = &cursor.text {
                            let _ =
                                text.line
                                    .paint(text.origin, line_height, TextAlign::Left, None, window, cx);
                        }
                    }
                    CursorKind::Beam => {
                        window.paint_quad(fill(Bounds::new(b.origin, size(px(2.), b.size.height)), colour));
                    }
                    CursorKind::Underline => {
                        let y = b.origin.y + b.size.height - px(2.);
                        window.paint_quad(fill(
                            Bounds::new(point(b.origin.x, y), size(b.size.width, px(2.))),
                            colour,
                        ));
                    }
                }
            }
        }
        if let Some((rect, text)) = &state.preedit {
            window.paint_quad(fill(*rect, rgb(theme::bg::input())));
            let _ = text
                .line
                .paint(text.origin, line_height, TextAlign::Left, None, window, cx);
        }
        diagnostics::panel_end(probe, 0);
    }
}

/// Longest a frame waits for the grid. The reader holds it for about a millisecond per
/// slice; only a reflow holds it longer, and then the last snapshot is drawn instead.
const LOCK_WAIT: Duration = Duration::from_millis(3);

fn lock_briefly(term: &FairMutex<TerminalTerm>) -> Option<impl std::ops::Deref<Target = TerminalTerm> + '_> {
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        if let Some(guard) = term.try_lock_unfair() {
            return Some(guard);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::yield_now();
    }
}

/// Rows whose cells differ from the previous snapshot (diagnostics only).
fn changed_rows(previous: Option<&GridSnapshot>, current: &GridSnapshot) -> u32 {
    match previous {
        Some(prev) if prev.lines.len() == current.lines.len() => prev
            .lines
            .iter()
            .zip(&current.lines)
            .filter(|(a, b)| a != b)
            .count() as u32,
        _ => current.lines.len() as u32,
    }
}
