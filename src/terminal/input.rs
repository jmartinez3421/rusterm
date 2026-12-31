//! Teclas, pegado y ratón a bytes xterm. Funciones puras.

use alacritty_terminal::term::TermMode;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub cmd: bool,
}

impl Mods {
    fn any(self) -> bool {
        self != Self::default()
    }

    /// Parámetro de modificadores de xterm: 1 más shift, alt y ctrl.
    fn xterm(self) -> u8 {
        1 + self.shift as u8 + 2 * self.alt as u8 + 4 * self.ctrl as u8
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ScrollAction {
    /// Desplaza el historial; positivo hacia arriba.
    Display(i32),
    Write(Vec<u8>),
}

/// Bytes de una tecla especial. `None` significa que es texto: lo entrega el IME, que es
/// quien conoce la distribución, las teclas muertas y los caracteres de Option (`@`, `#`, `{`).
pub fn key_bytes(key: &str, mods: Mods, mode: TermMode) -> Option<Vec<u8>> {
    let bytes = |text: &str| Some(text.as_bytes().to_vec());

    if mods.cmd {
        return match key {
            "left" => bytes("\x01"),
            "right" => bytes("\x05"),
            "backspace" => bytes("\x15"),
            _ => None,
        };
    }

    // Salto de palabra como en el resto de macOS; los programas a pantalla completa
    // reciben la secuencia de xterm.
    if mods.alt && !mods.ctrl && !mods.shift && !mode.contains(TermMode::ALT_SCREEN) {
        match key {
            "left" => return bytes("\x1bb"),
            "right" => return bytes("\x1bf"),
            _ => {}
        }
    }

    let simple = match key {
        "enter" => Some("\r"),
        "escape" => Some("\x1b"),
        "tab" if mods.shift => Some("\x1b[Z"),
        "tab" => Some("\t"),
        "backspace" if mods.ctrl => Some("\x08"),
        "backspace" => Some("\x7f"),
        _ => None,
    };
    if let Some(simple) = simple {
        return bytes(&if mods.alt {
            format!("\x1b{simple}")
        } else {
            simple.to_owned()
        });
    }

    let letter = match key {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" => Some('S'),
        _ => None,
    };
    if let Some(letter) = letter {
        let application = mode.contains(TermMode::APP_CURSOR) || key.starts_with('f');
        return bytes(&if mods.any() {
            format!("\x1b[1;{}{letter}", mods.xterm())
        } else if application {
            format!("\x1bO{letter}")
        } else {
            format!("\x1b[{letter}")
        });
    }

    let number = match key {
        "insert" => Some(2),
        "delete" => Some(3),
        "pageup" => Some(5),
        "pagedown" => Some(6),
        "f5" => Some(15),
        "f6" => Some(17),
        "f7" => Some(18),
        "f8" => Some(19),
        "f9" => Some(20),
        "f10" => Some(21),
        "f11" => Some(23),
        "f12" => Some(24),
        _ => None,
    };
    if let Some(number) = number {
        return bytes(&if mods.any() {
            format!("\x1b[{number};{}~", mods.xterm())
        } else {
            format!("\x1b[{number}~")
        });
    }

    if mods.ctrl {
        let control = control_byte(key)?;
        return Some(if mods.alt {
            vec![0x1b, control]
        } else {
            vec![control]
        });
    }
    None
}

fn control_byte(key: &str) -> Option<u8> {
    if key == "space" {
        return Some(0);
    }
    let &[byte] = key.as_bytes() else {
        return None;
    };
    match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'@' | b'['..=b'_' => Some(byte & 0x1f),
        b'2' => Some(0),
        b'3'..=b'7' => Some(byte - b'3' + 0x1b),
        b'8' | b'?' => Some(0x7f),
        b'/' | b'-' => Some(0x1f),
        _ => None,
    }
}

/// Texto pegado. Sin caracteres ESC cuando va delimitado: así el contenido no puede
/// cerrar el delimitador y colar órdenes.
pub fn paste_bytes(text: &str, mode: TermMode) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
    } else {
        text.into_bytes()
    }
}

/// Informe de ratón para una celda (desde 0). `button` es el código xterm: 0-2 botones,
/// 64/65 rueda, más 32 si es movimiento.
pub fn mouse_report(
    button: u8,
    pressed: bool,
    mods: Mods,
    col: usize,
    line: usize,
    mode: TermMode,
) -> Option<Vec<u8>> {
    if !mode.intersects(TermMode::MOUSE_MODE) {
        return None;
    }
    let modifiers = 4 * mods.shift as u8 + 8 * mods.alt as u8 + 16 * mods.ctrl as u8;
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if pressed { 'M' } else { 'm' };
        let button = button + modifiers;
        return Some(format!("\x1b[<{button};{};{}{end}", col + 1, line + 1).into_bytes());
    }
    // El formato clásico codifica cada coordenada en un byte.
    let coordinate = |value: usize| u8::try_from(value + 33).ok();
    let button = if pressed { button } else { 3 };
    Some(vec![
        0x1b,
        b'[',
        b'M',
        32 + button + modifiers,
        coordinate(col)?,
        coordinate(line)?,
    ])
}

/// Qué hacer con la rueda. `lines` positivo es hacia arriba; shift fuerza el historial.
pub fn scroll_action(
    lines: i32,
    mods: Mods,
    col: usize,
    line: usize,
    mode: TermMode,
) -> ScrollAction {
    let repeat = lines.unsigned_abs() as usize;
    if mods.shift {
        return ScrollAction::Display(lines);
    }
    let button = if lines > 0 { 64 } else { 65 };
    if let Some(report) = mouse_report(button, true, mods, col, line, mode) {
        return ScrollAction::Write(report.repeat(repeat));
    }
    if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
        let arrow: &[u8] = if lines > 0 { b"\x1bOA" } else { b"\x1bOB" };
        return ScrollAction::Write(arrow.repeat(repeat));
    }
    ScrollAction::Display(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods {
        shift: false,
        alt: false,
        ctrl: false,
        cmd: false,
    };
    const SHIFT: Mods = Mods {
        shift: true,
        ..NONE
    };
    const ALT: Mods = Mods { alt: true, ..NONE };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    const CMD: Mods = Mods { cmd: true, ..NONE };

    #[track_caller]
    fn key(key: &str, mods: Mods, mode: TermMode, expected: &str) {
        let bytes = key_bytes(key, mods, mode).expect("la tecla debería producir bytes");
        assert_eq!(String::from_utf8_lossy(&bytes), expected);
    }

    #[test]
    fn special_keys_use_xterm_sequences() {
        let mode = TermMode::empty();
        key("up", NONE, mode, "\x1b[A");
        key("up", NONE, TermMode::APP_CURSOR, "\x1bOA");
        key("up", SHIFT, TermMode::APP_CURSOR, "\x1b[1;2A");
        key("home", NONE, mode, "\x1b[H");
        key("enter", NONE, mode, "\r");
        key("tab", NONE, mode, "\t");
        key("tab", SHIFT, mode, "\x1b[Z");
        key("escape", NONE, mode, "\x1b");
        key("backspace", NONE, mode, "\x7f");
        key("backspace", ALT, mode, "\x1b\x7f");
        key("delete", NONE, mode, "\x1b[3~");
        key("pagedown", CTRL, mode, "\x1b[6;5~");
        key("f1", NONE, mode, "\x1bOP");
        key("f1", SHIFT, mode, "\x1b[1;2P");
        key("f5", NONE, mode, "\x1b[15~");
    }

    #[test]
    fn control_keys_produce_control_bytes() {
        let mode = TermMode::empty();
        key("c", CTRL, mode, "\x03");
        key("space", CTRL, mode, "\0");
        key("[", CTRL, mode, "\x1b");
        key("/", CTRL, mode, "\x1f");
        key("c", Mods { alt: true, ..CTRL }, mode, "\x1b\x03");
        assert_eq!(key_bytes("ñ", CTRL, mode), None);
    }

    #[test]
    fn macos_editing_shortcuts_work_in_the_shell() {
        let shell = TermMode::empty();
        key("left", ALT, shell, "\x1bb");
        key("right", ALT, shell, "\x1bf");
        key("left", ALT, TermMode::ALT_SCREEN, "\x1b[1;3D");
        key("left", CMD, shell, "\x01");
        key("right", CMD, shell, "\x05");
        key("backspace", CMD, shell, "\x15");
        assert_eq!(key_bytes("k", CMD, shell), None);
    }

    #[test]
    fn option_characters_are_text() {
        for name in ["2", "e", "n", "`"] {
            assert_eq!(key_bytes(name, ALT, TermMode::empty()), None);
        }
        assert_eq!(key_bytes("a", NONE, TermMode::empty()), None);
        assert_eq!(key_bytes("space", NONE, TermMode::empty()), None);
    }

    #[test]
    fn paste_normalizes_newlines_and_cannot_escape_the_bracket() {
        assert_eq!(paste_bytes("a\r\nb\n", TermMode::empty()), b"a\rb\r");
        assert_eq!(
            paste_bytes("ls\x1b[201~\nrm", TermMode::BRACKETED_PASTE),
            b"\x1b[200~ls[201~\rrm\x1b[201~"
        );
    }

    #[test]
    fn mouse_reports_follow_the_active_protocol() {
        let click = TermMode::MOUSE_REPORT_CLICK;
        let sgr = click | TermMode::SGR_MOUSE;
        assert_eq!(mouse_report(0, true, NONE, 2, 4, TermMode::empty()), None);
        assert_eq!(
            mouse_report(0, true, NONE, 2, 4, sgr).as_deref(),
            Some(&b"\x1b[<0;3;5M"[..])
        );
        assert_eq!(
            mouse_report(0, false, NONE, 2, 4, sgr).as_deref(),
            Some(&b"\x1b[<0;3;5m"[..])
        );
        assert_eq!(
            mouse_report(0, true, CTRL, 2, 4, sgr).as_deref(),
            Some(&b"\x1b[<16;3;5M"[..])
        );
        assert_eq!(
            mouse_report(0, true, NONE, 2, 4, click).as_deref(),
            Some(&b"\x1b[M #%"[..])
        );
        assert_eq!(
            mouse_report(0, false, NONE, 2, 4, click).as_deref(),
            Some(&b"\x1b[M##%"[..])
        );
        assert_eq!(mouse_report(0, true, NONE, 300, 4, click), None);
    }

    #[test]
    fn wheel_goes_to_history_arrows_or_mouse() {
        let alt = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
        let mouse = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE | alt;
        let write = |bytes: &[u8]| ScrollAction::Write(bytes.to_vec());
        assert_eq!(
            scroll_action(3, NONE, 0, 0, TermMode::empty()),
            ScrollAction::Display(3)
        );
        assert_eq!(scroll_action(2, NONE, 0, 0, alt), write(b"\x1bOA\x1bOA"));
        assert_eq!(scroll_action(-1, NONE, 0, 0, alt), write(b"\x1bOB"));
        assert_eq!(scroll_action(1, NONE, 0, 0, mouse), write(b"\x1b[<64;1;1M"));
        assert_eq!(
            scroll_action(-1, NONE, 0, 0, mouse),
            write(b"\x1b[<65;1;1M")
        );
        assert_eq!(
            scroll_action(1, SHIFT, 0, 0, mouse),
            ScrollAction::Display(1)
        );
    }
}
