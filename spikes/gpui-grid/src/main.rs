//! Spike S1 + S2: custom grid element painted in 4 panels (perf, metrics, Retina),
//! IME preedit via EntityInputHandler, keystroke/modifier logging.
use std::borrow::Cow;
use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable,
    Font, GlobalElementId, Hsla, KeyDownEvent, LayoutId, Pixels, Point, SharedString, Style,
    TextRun, UTF16Selection, UnderlineStyle, Window, WindowBounds, WindowControlArea,
    WindowOptions, TitlebarOptions, div, fill, font, point, prelude::*, px, relative, rgb, size,
};
use gpui_platform::application;

const CELL_FONT: &str = "JetBrains Mono";
const FONT_SIZE: f32 = 13.0;
const LINE_HEIGHT: f32 = 20.0;

struct Panel {
    index: usize,
    focus: FocusHandle,
    frame: u64,
    stress: bool,
    committed: String,
    marked: Option<String>,
    last_cursor_bounds: Option<Bounds<Pixels>>,
    paint_times: Vec<Duration>,
    last_report: Instant,
}

impl Focusable for Panel {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.focus.clone() }
}

impl Panel {
    fn on_key_down(&mut self, ev: &KeyDownEvent, _w: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        println!(
            "KEY panel={} key={:?} key_char={:?} ctrl={} alt={} shift={} cmd={} prefer_char_input={}",
            self.index, ev.keystroke.key, ev.keystroke.key_char, m.control, m.alt, m.shift, m.platform,
            ev.prefer_character_input
        );
        if ev.keystroke.key == "backspace" { self.committed.pop(); cx.notify(); }
        if ev.keystroke.key == "enter" { self.committed.clear(); cx.notify(); }
    }
}

impl EntityInputHandler for Panel {
    fn text_for_range(&mut self, _r: Range<usize>, _a: &mut Option<Range<usize>>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<String> { None }
    fn selected_text_range(&mut self, _i: bool, _w: &mut Window, _cx: &mut Context<Self>) -> Option<UTF16Selection> {
        let n = self.marked.as_ref().map(|m| m.encode_utf16().count()).unwrap_or(0);
        Some(UTF16Selection { range: n..n, reversed: false })
    }
    fn set_selected_text_range(&mut self, _r: Range<usize>, _w: &mut Window, _cx: &mut Context<Self>) {}
    fn text_length_utf16(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        Some(self.marked.as_ref().map(|m| m.encode_utf16().count()).unwrap_or(0))
    }
    fn marked_text_range(&self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|m| 0..m.encode_utf16().count())
    }
    fn unmark_text(&mut self, _w: &mut Window, cx: &mut Context<Self>) {
        println!("IME unmark (marked was {:?})", self.marked);
        self.marked = None; cx.notify();
    }
    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, _w: &mut Window, cx: &mut Context<Self>) {
        println!("IME commit {text:?} range={r:?}");
        self.marked = None; self.committed.push_str(text); cx.notify();
    }
    fn replace_and_mark_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, sel: Option<Range<usize>>, _w: &mut Window, cx: &mut Context<Self>) {
        println!("IME mark {text:?} range={r:?} sel={sel:?}");
        self.marked = if text.is_empty() { None } else { Some(text.to_string()) }; cx.notify();
    }
    fn bounds_for_range(&mut self, _r: Range<usize>, _b: Bounds<Pixels>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        self.last_cursor_bounds
    }
    fn character_index_for_point(&mut self, _p: Point<Pixels>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<usize> { None }
}

struct GridElement { panel: Entity<Panel> }


const PALETTE: [u32; 8] = [0xE6E8EB, 0x7FB4FF, 0xB48CFF, 0xF5C46A, 0x4CC38A, 0xF28B8B, 0x4FD1E0, 0xA9AEB6];

impl gpui::Element for GridElement {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<gpui::ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }
    fn request_layout(&mut self, _id: Option<&GlobalElementId>, _i: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(&mut self, _id: Option<&GlobalElementId>, _i: Option<&gpui::InspectorElementId>, _b: Bounds<Pixels>, _r: &mut (), _w: &mut Window, _cx: &mut App) {}
    fn paint(&mut self, _id: Option<&GlobalElementId>, _i: Option<&gpui::InspectorElementId>, bounds: Bounds<Pixels>, _r: &mut (), _p: &mut (), window: &mut Window, cx: &mut App) {
        let t0 = Instant::now();
        let f: Font = font(CELL_FONT);
        let font_size = px(FONT_SIZE);
        let font_id = window.text_system().resolve_font(&f);
        let cell_w = window.text_system().advance(font_id, font_size, 'm').map(|s| s.width).unwrap_or(px(8.));
        let line_h = px(LINE_HEIGHT);
        let cols = ((bounds.size.width / cell_w).floor() as usize).max(1);
        let rows = ((bounds.size.height / line_h).floor() as usize).max(1);
        let (frame, stress, committed, marked, focused) = {
            let p = self.panel.read(cx);
            (p.frame, p.stress, p.committed.clone(), p.marked.clone(), p.focus.is_focused(window))
        };
        window.paint_quad(fill(bounds, rgb(0x0E1013)));
        for row in 0..rows {
            let origin = point(bounds.origin.x, bounds.origin.y + line_h * row as f32);
            let (text, runs): (String, Vec<TextRun>) = if row == 0 {
                let s = format!("panel {} {}x{} cell_w={:.2} scale={}", self.panel.entity_id(), cols, rows, f32::from(cell_w), window.scale_factor());
                let len = s.len();
                (s, vec![run(&f, len, PALETTE[0], false)])
            } else if row == 1 {
                let s: String = "┌─┬─┐│█▀▄░▒▓".chars().cycle().take(cols).collect();
                let len = s.len();
                (s, vec![run(&f, len, PALETTE[1], false)])
            } else if row == 2 {
                let s = format!("> {committed}");
                let len = s.len();
                (s, vec![run(&f, len, PALETTE[4], false)])
            } else {
                // 8-char runs with rotating colours; content shifts every frame when stressing.
                let shift = if stress { frame as usize + self.panel.entity_id().as_u64() as usize * 13 } else { 0 };
                let mut s = String::with_capacity(cols);
                let mut runs = Vec::new();
                let mut c = 0;
                while c < cols {
                    let n = 8.min(cols - c);
                    let chunk: String = (0..n).map(|k| (b'!' + ((row * 7 + c + k + shift) % 90) as u8) as char).collect();
                    runs.push(run(&f, chunk.len(), PALETTE[(c / 8 + row + shift) % 8], (c / 8) % 3 == 0));
                    s.push_str(&chunk);
                    c += n;
                }
                (s, runs)
            };
            let shaped = window.text_system().shape_line(SharedString::from(text), font_size, &runs, Some(cell_w));
            let _ = shaped.paint(origin, line_h, gpui::TextAlign::Left, None, window, cx);
        }
        // Cursor on row 2 after the committed text; preedit drawn inline there.
        let cursor_col = 2 + committed.chars().count();
        let cursor_origin = point(bounds.origin.x + cell_w * cursor_col as f32, bounds.origin.y + line_h * 2.);
        if let Some(m) = &marked {
            let r = TextRun { underline: Some(UnderlineStyle { color: Some(rgb(0xF5C46A).into()), thickness: px(1.), wavy: false }), ..run(&f, m.len(), 0xF5C46A, false) };
            let shaped = window.text_system().shape_line(SharedString::from(m.clone()), font_size, &[r], Some(cell_w));
            window.paint_quad(fill(Bounds::new(cursor_origin, size(shaped.width, line_h)), rgb(0x1C1F24)));
            let _ = shaped.paint(cursor_origin, line_h, gpui::TextAlign::Left, None, window, cx);
        } else if focused {
            window.paint_quad(fill(Bounds::new(cursor_origin, size(cell_w, line_h)), rgb(0x7FB4FF)));
        }
        let cursor_bounds = Bounds::new(cursor_origin, size(cell_w, line_h));
        let focus = self.panel.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.panel.clone()), cx);
        let dt = t0.elapsed();
        self.panel.update(cx, |p, _| {
            p.last_cursor_bounds = Some(cursor_bounds);
            p.paint_times.push(dt);
            if p.last_report.elapsed() > Duration::from_secs(2) && !p.paint_times.is_empty() {
                let n = p.paint_times.len();
                let avg = p.paint_times.iter().sum::<Duration>() / n as u32;
                let max = p.paint_times.iter().max().copied().unwrap_or_default();
                println!("PERF panel={} {}x{} frames={} avg_paint={:?} max_paint={:?}", p.index, cols, rows, n, avg, max);
                p.paint_times.clear();
                p.last_report = Instant::now();
            }
        });
        if stress { window.request_animation_frame(); }
    }
}

fn run(f: &Font, len: usize, color: u32, bold: bool) -> TextRun {
    let mut font = f.clone();
    if bold { font.weight = gpui::FontWeight::BOLD; }
    TextRun { len, font, color: Hsla::from(rgb(color)), background_color: None, underline: None, strikethrough: None }
}

impl Render for Panel {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frame += 1;
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|p, _, w, cx| p.focus.focus(w, cx)))
            .child(GridElement { panel: cx.entity() })
    }
}

struct Root { panels: Vec<Entity<Panel>> }

impl Render for Root {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = &self.panels;
        let col = |a: &Entity<Panel>, b: &Entity<Panel>| div().flex().flex_col().flex_1().gap(px(1.)).child(div().flex_1().child(a.clone())).child(div().flex_1().child(b.clone()));
        div().size_full().flex().flex_col().bg(rgb(0x23262C)).font_family("Inter").text_color(rgb(0xE6E8EB))
            .child(div().h(px(40.)).flex_none().bg(rgb(0x121418)).window_control_area(WindowControlArea::Drag).pl(px(80.)).flex().items_center().text_size(px(13.)).child("VTT spike — S1 grid / S2 IME (click top-left panel, type)"))
            .child(div().flex_1().flex().gap(px(1.)).child(col(&p[0], &p[2])).child(col(&p[1], &p[3])))
    }
}

fn main() {
    let stress = std::env::var("STRESS").is_ok();
    application().run(move |cx: &mut App| {
        let fonts: Vec<Cow<'static, [u8]>> = vec![
            Cow::Borrowed(include_bytes!("../../../assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf")),
            Cow::Borrowed(include_bytes!("../../../assets/fonts/jetbrains-mono/JetBrainsMono-Bold.ttf")),
            Cow::Borrowed(include_bytes!("../../../assets/fonts/inter/Inter-Regular.ttf")),
        ];
        cx.text_system().add_fonts(fonts).expect("fonts");
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions { title: Some("VTT spike".into()), appears_transparent: true, traffic_light_position: Some(point(px(14.), px(13.))) }),
                ..Default::default()
            },
            move |window, cx| {
                let panels: Vec<_> = (0..4).map(|i| cx.new(|cx| Panel {
                    index: i, focus: cx.focus_handle(), frame: 0, stress, committed: String::new(), marked: None,
                    last_cursor_bounds: None, paint_times: Vec::new(), last_report: Instant::now(),
                })).collect();
                let fi: usize = std::env::var("FOCUS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
                let fh = panels[fi].read(cx).focus.clone();
                fh.focus(window, cx);
                cx.new(|_| Root { panels })
            },
        ).detach_and_log_err(cx);
        cx.activate(true);
    });
}
