//! Encodes keys, pastes and mouse events into the bytes a terminal program expects
//! (xterm conventions).

use alacritty_terminal::term::TermMode;

/// A key press, independent of the UI toolkit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyInput<'a> {
    /// Key name as GPUI reports it: `"a"`, `"enter"`, `"left"`, `"f5"`, `"space"`…
    pub key: &'a str,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
}

/// Returns the bytes for keys the terminal handles itself, or `None` to let the text
/// input system insert the character (plain typing, Option-composed characters, IME).
pub fn encode_key(key: &KeyInput<'_>, mode: TermMode, option_as_meta: bool) -> Option<Vec<u8>> {
    if key.cmd {
        return None;
    }
    let modifier = 1 + u8::from(key.shift) + 2 * u8::from(key.alt) + 4 * u8::from(key.ctrl);
    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    let meta = |bytes: &[u8]| {
        let mut out = Vec::with_capacity(bytes.len() + 1);
        if key.alt {
            out.push(0x1b);
        }
        out.extend_from_slice(bytes);
        out
    };

    let cursor = |final_byte: u8| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{}", final_byte as char).into_bytes()
        } else if app_cursor {
            vec![0x1b, b'O', final_byte]
        } else {
            vec![0x1b, b'[', final_byte]
        }
    };
    let tilde = |code: u8| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[{code};{modifier}~")
        } else {
            format!("\x1b[{code}~")
        }
        .into_bytes()
    };
    let ss3 = |final_byte: u8| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{}", final_byte as char).into_bytes()
        } else {
            vec![0x1b, b'O', final_byte]
        }
    };

    let bytes = match key.key {
        "enter" => meta(b"\r"),
        "tab" if key.shift => b"\x1b[Z".to_vec(),
        "tab" => meta(b"\t"),
        "backspace" if key.ctrl => meta(&[0x08]),
        "backspace" => meta(&[0x7f]),
        "escape" => meta(&[0x1b]),
        "space" if key.ctrl => meta(&[0x00]),
        "up" => cursor(b'A'),
        "down" => cursor(b'B'),
        "right" => cursor(b'C'),
        "left" => cursor(b'D'),
        "home" => cursor(b'H'),
        "end" => cursor(b'F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f1" => ss3(b'P'),
        "f2" => ss3(b'Q'),
        "f3" => ss3(b'R'),
        "f4" => ss3(b'S'),
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        k if key.ctrl => {
            let c = single_char(k)?;
            meta(&[control_byte(c)?])
        }
        k if key.alt && option_as_meta => {
            let c = if k == "space" { ' ' } else { single_char(k)? };
            let c = if key.shift { c.to_ascii_uppercase() } else { c };
            let mut buf = [0u8; 4];
            meta(c.encode_utf8(&mut buf).as_bytes())
        }
        _ => return None,
    };
    Some(bytes)
}

fn single_char(key: &str) -> Option<char> {
    let mut chars = key.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

/// Ctrl+key as a C0 control byte.
fn control_byte(c: char) -> Option<u8> {
    match c.to_ascii_lowercase() {
        c @ 'a'..='z' => Some(c as u8 - b'a' + 1),
        '@' | '2' | ' ' => Some(0x00),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' | '7' | '/' => Some(0x1f),
        '8' | '?' => Some(0x7f),
        _ => None,
    }
}

/// Text from the clipboard, wrapped for bracketed paste when the program enabled it.
pub fn encode_paste(text: &str, mode: TermMode) -> Vec<u8> {
    if mode.contains(TermMode::BRACKETED_PASTE) {
        // Strip ESC so pasted text cannot end the bracket early and inject commands.
        let clean: String = text.chars().filter(|&c| c != '\x1b').collect();
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press,
    Release,
    /// Motion with `button` held (or `None` for plain motion in any-event mode).
    Motion,
}

/// A mouse event at a grid cell (0-based).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseInput {
    pub button: Option<MouseButton>,
    pub action: MouseAction,
    pub col: usize,
    pub line: usize,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

/// True if the program asked for mouse events (and Shift is not overriding it).
pub fn mouse_reporting(mode: TermMode, shift_held: bool) -> bool {
    mode.intersects(TermMode::MOUSE_MODE) && !shift_held
}

/// Encodes a mouse event for the program, or `None` if its mode doesn't want it.
pub fn encode_mouse(input: MouseInput, mode: TermMode) -> Option<Vec<u8>> {
    let motion = input.action == MouseAction::Motion;
    if motion {
        let wanted = mode.contains(TermMode::MOUSE_MOTION)
            || (mode.contains(TermMode::MOUSE_DRAG) && input.button.is_some());
        if !wanted {
            return None;
        }
    } else if !mode.intersects(TermMode::MOUSE_MODE) {
        return None;
    }
    let sgr = mode.contains(TermMode::SGR_MOUSE);
    let mut code: u8 = match input.button {
        Some(MouseButton::Left) => 0,
        Some(MouseButton::Middle) => 1,
        Some(MouseButton::Right) => 2,
        Some(MouseButton::WheelUp) => 64,
        Some(MouseButton::WheelDown) => 65,
        None => 3,
    };
    if input.action == MouseAction::Release && !sgr {
        code = 3;
    }
    if motion {
        code += 32;
    }
    code += 4 * u8::from(input.shift) + 8 * u8::from(input.alt) + 16 * u8::from(input.ctrl);
    let (x, y) = (input.col + 1, input.line + 1);
    if sgr {
        let suffix = if input.action == MouseAction::Release {
            'm'
        } else {
            'M'
        };
        Some(format!("\x1b[<{code};{x};{y}{suffix}").into_bytes())
    } else {
        // Classic X10 encoding only covers 223 columns/rows.
        if x > 223 || y > 223 {
            return None;
        }
        Some(vec![0x1b, b'[', b'M', 32 + code, 32 + x as u8, 32 + y as u8])
    }
}

/// Focus reporting (mode 1004): `ESC [ I` on focus, `ESC [ O` on blur.
pub fn encode_focus(focused: bool, mode: TermMode) -> Option<&'static [u8]> {
    mode.contains(TermMode::FOCUS_IN_OUT)
        .then_some(if focused { b"\x1b[I" } else { b"\x1b[O" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> KeyInput<'_> {
        KeyInput {
            key: name,
            ..Default::default()
        }
    }

    #[test]
    fn plain_text_is_left_to_the_input_system() {
        assert_eq!(encode_key(&key("a"), TermMode::empty(), false), None);
        let opt_a = KeyInput {
            alt: true,
            ..key("a")
        };
        assert_eq!(
            encode_key(&opt_a, TermMode::empty(), false),
            None,
            "Option composes å"
        );
        let cmd_c = KeyInput {
            cmd: true,
            ..key("c")
        };
        assert_eq!(encode_key(&cmd_c, TermMode::empty(), true), None);
    }

    #[test]
    fn special_keys() {
        let m = TermMode::empty();
        assert_eq!(encode_key(&key("enter"), m, false).unwrap(), b"\r");
        assert_eq!(encode_key(&key("backspace"), m, false).unwrap(), [0x7f]);
        assert_eq!(encode_key(&key("escape"), m, false).unwrap(), [0x1b]);
        assert_eq!(
            encode_key(
                &KeyInput {
                    shift: true,
                    ..key("tab")
                },
                m,
                false
            )
            .unwrap(),
            b"\x1b[Z"
        );
        assert_eq!(encode_key(&key("delete"), m, false).unwrap(), b"\x1b[3~");
        assert_eq!(encode_key(&key("f1"), m, false).unwrap(), b"\x1bOP");
        assert_eq!(encode_key(&key("f12"), m, false).unwrap(), b"\x1b[24~");
    }

    #[test]
    fn cursor_keys_follow_app_cursor_mode_and_modifiers() {
        assert_eq!(
            encode_key(&key("up"), TermMode::empty(), false).unwrap(),
            b"\x1b[A"
        );
        assert_eq!(
            encode_key(&key("up"), TermMode::APP_CURSOR, false).unwrap(),
            b"\x1bOA"
        );
        let ctrl_left = KeyInput {
            ctrl: true,
            ..key("left")
        };
        assert_eq!(
            encode_key(&ctrl_left, TermMode::APP_CURSOR, false).unwrap(),
            b"\x1b[1;5D"
        );
        let shift_alt_right = KeyInput {
            shift: true,
            alt: true,
            ..key("right")
        };
        assert_eq!(
            encode_key(&shift_alt_right, TermMode::empty(), false).unwrap(),
            b"\x1b[1;4C"
        );
    }

    #[test]
    fn control_combinations() {
        let ctrl = |k| KeyInput { ctrl: true, ..key(k) };
        assert_eq!(encode_key(&ctrl("c"), TermMode::empty(), false).unwrap(), [0x03]);
        assert_eq!(encode_key(&ctrl("["), TermMode::empty(), false).unwrap(), [0x1b]);
        assert_eq!(
            encode_key(&ctrl("space"), TermMode::empty(), false).unwrap(),
            [0x00]
        );
        assert_eq!(encode_key(&ctrl("/"), TermMode::empty(), false).unwrap(), [0x1f]);
        let ctrl_alt_x = KeyInput {
            ctrl: true,
            alt: true,
            ..key("x")
        };
        assert_eq!(
            encode_key(&ctrl_alt_x, TermMode::empty(), false).unwrap(),
            [0x1b, 0x18]
        );
    }

    #[test]
    fn option_as_meta_prefixes_escape() {
        let alt_b = KeyInput {
            alt: true,
            ..key("b")
        };
        assert_eq!(encode_key(&alt_b, TermMode::empty(), true).unwrap(), b"\x1bb");
        let alt_shift_b = KeyInput {
            alt: true,
            shift: true,
            ..key("b")
        };
        assert_eq!(
            encode_key(&alt_shift_b, TermMode::empty(), true).unwrap(),
            b"\x1bB"
        );
        let alt_enter = KeyInput {
            alt: true,
            ..key("enter")
        };
        assert_eq!(
            encode_key(&alt_enter, TermMode::empty(), false).unwrap(),
            b"\x1b\r"
        );
    }

    #[test]
    fn paste_brackets_and_strips_escape() {
        assert_eq!(encode_paste("a\nb", TermMode::empty()), b"a\rb");
        assert_eq!(
            encode_paste("x\x1b[201~rm", TermMode::BRACKETED_PASTE),
            b"\x1b[200~x[201~rm\x1b[201~"
        );
    }

    #[test]
    fn mouse_sgr_and_x10() {
        let press = MouseInput {
            button: Some(MouseButton::Left),
            action: MouseAction::Press,
            col: 4,
            line: 9,
            shift: false,
            alt: false,
            ctrl: false,
        };
        let sgr = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        assert_eq!(encode_mouse(press, sgr).unwrap(), b"\x1b[<0;5;10M");
        let release = MouseInput {
            action: MouseAction::Release,
            ..press
        };
        assert_eq!(encode_mouse(release, sgr).unwrap(), b"\x1b[<0;5;10m");
        assert_eq!(
            encode_mouse(press, TermMode::MOUSE_REPORT_CLICK).unwrap(),
            vec![0x1b, b'[', b'M', 32, 37, 42]
        );
        assert_eq!(
            encode_mouse(release, TermMode::MOUSE_REPORT_CLICK).unwrap()[3],
            32 + 3
        );
        let wheel = MouseInput {
            button: Some(MouseButton::WheelDown),
            ..press
        };
        assert_eq!(encode_mouse(wheel, sgr).unwrap(), b"\x1b[<65;5;10M");
        assert_eq!(encode_mouse(press, TermMode::empty()), None);
    }

    #[test]
    fn mouse_motion_needs_drag_or_motion_mode() {
        let drag = MouseInput {
            button: Some(MouseButton::Left),
            action: MouseAction::Motion,
            col: 0,
            line: 0,
            shift: false,
            alt: false,
            ctrl: false,
        };
        let click_only = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        assert_eq!(encode_mouse(drag, click_only), None);
        assert_eq!(
            encode_mouse(drag, TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE).unwrap(),
            b"\x1b[<32;1;1M"
        );
        let hover = MouseInput { button: None, ..drag };
        assert_eq!(
            encode_mouse(hover, TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE),
            None
        );
        assert_eq!(
            encode_mouse(hover, TermMode::MOUSE_MOTION | TermMode::SGR_MOUSE).unwrap(),
            b"\x1b[<35;1;1M"
        );
        assert!(!mouse_reporting(TermMode::MOUSE_REPORT_CLICK, true));
    }

    #[test]
    fn focus_reports_only_when_enabled() {
        assert_eq!(encode_focus(true, TermMode::empty()), None);
        assert_eq!(encode_focus(false, TermMode::FOCUS_IN_OUT), Some(&b"\x1b[O"[..]));
    }
}
