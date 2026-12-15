//! Encoder input: event crossterm → byte escape sequence ala xterm (legacy),
//! dengan memperhatikan mode terminal remote. Semua fungsi murni.

use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::backend::{InputMode, MouseEnc, MouseMode};

const ESC: u8 = 0x1b;

/// Hasil terjemahan event mouse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MouseAction {
    /// Kirim byte ini ke remote.
    Send(Vec<u8>),
    /// Geser scrollback lokal (positif = ke atas).
    Scroll(i32),
    None,
}

/// Jumlah baris per notch roda mouse.
pub const WHEEL_LINES: i32 = 3;

fn modifier_param(m: KeyModifiers) -> u8 {
    1 + m.contains(KeyModifiers::SHIFT) as u8
        + 2 * m.contains(KeyModifiers::ALT) as u8
        + 4 * m.contains(KeyModifiers::CONTROL) as u8
}

/// Byte kontrol untuk Ctrl+<c>, mengikuti konvensi xterm.
fn ctrl_byte(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 - b'a' + 1,
        '@' | ' ' | '2' => 0x00,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' | '~' => 0x1e,
        '_' | '7' | '/' | '-' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

/// CSI dengan final letter: `ESC [ final`, `ESC O final` (app mode / SS3), atau
/// `ESC [ 1 ; m final` bila ada modifier.
fn csi_letter(letter: u8, modp: u8, ss3: bool) -> Vec<u8> {
    if modp > 1 {
        format!("\x1b[1;{modp}{}", letter as char).into_bytes()
    } else if ss3 {
        vec![ESC, b'O', letter]
    } else {
        vec![ESC, b'[', letter]
    }
}

/// `ESC [ n ~` atau `ESC [ n ; m ~`.
fn csi_tilde(n: u8, modp: u8) -> Vec<u8> {
    if modp > 1 {
        format!("\x1b[{n};{modp}~").into_bytes()
    } else {
        format!("\x1b[{n}~").into_bytes()
    }
}

pub fn encode_key(ev: &KeyEvent, mode: &InputMode) -> Option<Vec<u8>> {
    if ev.kind == KeyEventKind::Release {
        return None;
    }
    let m = ev.modifiers;
    let alt = m.contains(KeyModifiers::ALT);
    let ctrl = m.contains(KeyModifiers::CONTROL);
    let modp = modifier_param(m);
    let with_alt = |mut v: Vec<u8>| {
        if alt {
            v.insert(0, ESC);
        }
        v
    };

    let bytes = match ev.code {
        KeyCode::Char(c) => {
            if ctrl && let Some(b) = ctrl_byte(c) {
                return Some(with_alt(vec![b]));
            }
            let mut buf = [0u8; 4];
            with_alt(c.encode_utf8(&mut buf).as_bytes().to_vec())
        }
        KeyCode::Enter => with_alt(if mode.lnm {
            b"\r\n".to_vec()
        } else {
            vec![b'\r']
        }),
        // Ctrl+Backspace hanya sampai ke sini bila terminal memakai protokol
        // keyboard kitty (legacy mengirim ^H = Ctrl+H). Dikirim sebagai ^W
        // (hapus kata) yang dipahami bash, zsh, fish, vim, dan mode tty biasa.
        KeyCode::Backspace => with_alt(vec![if ctrl { 0x17 } else { 0x7f }]),
        KeyCode::Tab if m.contains(KeyModifiers::SHIFT) => b"\x1b[Z".to_vec(),
        KeyCode::Tab => with_alt(vec![b'\t']),
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Esc => with_alt(vec![ESC]),
        KeyCode::Up => csi_letter(b'A', modp, mode.app_cursor),
        KeyCode::Down => csi_letter(b'B', modp, mode.app_cursor),
        KeyCode::Right => csi_letter(b'C', modp, mode.app_cursor),
        KeyCode::Left => csi_letter(b'D', modp, mode.app_cursor),
        KeyCode::Home => csi_letter(b'H', modp, mode.app_cursor),
        KeyCode::End => csi_letter(b'F', modp, mode.app_cursor),
        KeyCode::Insert => csi_tilde(2, modp),
        KeyCode::Delete => csi_tilde(3, modp),
        KeyCode::PageUp => csi_tilde(5, modp),
        KeyCode::PageDown => csi_tilde(6, modp),
        KeyCode::F(n @ 1..=4) => csi_letter(b'P' + (n - 1), modp, true),
        KeyCode::F(n @ 5..=12) => {
            const CODES: [u8; 8] = [15, 17, 18, 19, 20, 21, 23, 24];
            csi_tilde(CODES[(n - 5) as usize], modp)
        }
        _ => return None,
    };
    Some(bytes)
}

/// Bungkus teks paste. Dengan bracketed paste, karakter ESC dibuang agar teks
/// tidak bisa "keluar" dari bracket (paste injection).
pub fn encode_paste(text: &str, mode: &InputMode) -> Vec<u8> {
    if mode.bracketed_paste {
        let mut out = b"\x1b[200~".to_vec();
        out.extend(text.bytes().filter(|&b| b != ESC));
        out.extend_from_slice(b"\x1b[201~");
        out
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

pub fn encode_focus(gained: bool, mode: &InputMode) -> Option<Vec<u8>> {
    mode.focus_events.then(|| {
        if gained {
            b"\x1b[I".to_vec()
        } else {
            b"\x1b[O".to_vec()
        }
    })
}

/// Terjemahkan event mouse. `area` = (x, y, width, height) pane terminal di layar.
pub fn encode_mouse(ev: &MouseEvent, area: (u16, u16, u16, u16), mode: &InputMode) -> MouseAction {
    let (ax, ay, aw, ah) = area;
    if ev.column < ax || ev.row < ay || ev.column >= ax + aw || ev.row >= ay + ah {
        return MouseAction::None;
    }
    let x = (ev.column - ax) as u32 + 1;
    let y = (ev.row - ay) as u32 + 1;

    if mode.mouse == MouseMode::Off {
        let lines = match ev.kind {
            MouseEventKind::ScrollUp => WHEEL_LINES,
            MouseEventKind::ScrollDown => -WHEEL_LINES,
            _ => return MouseAction::None,
        };
        if mode.alt_screen && mode.alternate_scroll {
            let arrow = if lines > 0 { b'A' } else { b'B' };
            let seq = csi_letter(arrow, 1, mode.app_cursor);
            return MouseAction::Send(seq.repeat(lines.unsigned_abs() as usize));
        }
        return MouseAction::Scroll(lines);
    }

    let button = |b: MouseButton| match b {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    };
    // (kode tombol, apakah release)
    let (mut code, release) = match ev.kind {
        MouseEventKind::Down(b) => (button(b), false),
        MouseEventKind::Up(b) => (button(b), true),
        MouseEventKind::Drag(b) if mode.mouse != MouseMode::Click => (button(b) + 32, false),
        MouseEventKind::Moved if mode.mouse == MouseMode::Motion => (3 + 32, false),
        MouseEventKind::ScrollUp => (64, false),
        MouseEventKind::ScrollDown => (65, false),
        MouseEventKind::ScrollLeft => (66, false),
        MouseEventKind::ScrollRight => (67, false),
        _ => return MouseAction::None,
    };
    let m = ev.modifiers;
    code += 4 * m.contains(KeyModifiers::SHIFT) as u32
        + 8 * m.contains(KeyModifiers::ALT) as u32
        + 16 * m.contains(KeyModifiers::CONTROL) as u32;

    match mode.mouse_enc {
        MouseEnc::Sgr => {
            let fin = if release { 'm' } else { 'M' };
            MouseAction::Send(format!("\x1b[<{code};{x};{y}{fin}").into_bytes())
        }
        enc => {
            if release {
                // X10 tidak tahu tombol mana yang dilepas.
                code = (code & !3) | 3;
            }
            let mut out = b"\x1b[M".to_vec();
            for v in [code, x, y] {
                let v = v + 32;
                match enc {
                    MouseEnc::Utf8 if v < 2048 => {
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(
                            char::from_u32(v).unwrap().encode_utf8(&mut buf).as_bytes(),
                        );
                    }
                    _ if v <= 255 => out.push(v as u8),
                    _ => return MouseAction::None,
                }
            }
            MouseAction::Send(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEventState, KeyModifiers as M};

    fn key(code: KeyCode, mods: M) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: mods,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }
    fn enc(code: KeyCode, mods: M) -> Vec<u8> {
        encode_key(&key(code, mods), &InputMode::default()).unwrap()
    }
    fn app() -> InputMode {
        InputMode {
            app_cursor: true,
            ..Default::default()
        }
    }

    #[test]
    fn printable_and_utf8() {
        assert_eq!(enc(KeyCode::Char('a'), M::NONE), b"a");
        assert_eq!(enc(KeyCode::Char('A'), M::SHIFT), b"A");
        assert_eq!(enc(KeyCode::Char('é'), M::NONE), "é".as_bytes());
    }

    #[test]
    fn control_keys() {
        assert_eq!(enc(KeyCode::Char('a'), M::CONTROL), [0x01]);
        assert_eq!(enc(KeyCode::Char('c'), M::CONTROL), [0x03]);
        assert_eq!(enc(KeyCode::Char('d'), M::CONTROL), [0x04]);
        assert_eq!(enc(KeyCode::Char('z'), M::CONTROL), [0x1a]);
        assert_eq!(enc(KeyCode::Char('['), M::CONTROL), [0x1b]);
        assert_eq!(enc(KeyCode::Char(' '), M::CONTROL), [0x00]);
        assert_eq!(enc(KeyCode::Char('A'), M::CONTROL | M::SHIFT), [0x01]);
    }

    #[test]
    fn alt_prefixes_escape() {
        assert_eq!(enc(KeyCode::Char('x'), M::ALT), b"\x1bx");
        assert_eq!(enc(KeyCode::Enter, M::ALT), b"\x1b\r");
        assert_eq!(enc(KeyCode::Char('a'), M::ALT | M::CONTROL), b"\x1b\x01");
    }

    #[test]
    fn editing_keys() {
        assert_eq!(enc(KeyCode::Enter, M::NONE), b"\r");
        assert_eq!(enc(KeyCode::Backspace, M::NONE), [0x7f]);
        assert_eq!(enc(KeyCode::Backspace, M::CONTROL), [0x17]);
        assert_eq!(enc(KeyCode::Backspace, M::ALT), [0x1b, 0x7f]);
        assert_eq!(enc(KeyCode::Char('h'), M::CONTROL), [0x08]);
        assert_eq!(enc(KeyCode::Tab, M::NONE), b"\t");
        assert_eq!(enc(KeyCode::BackTab, M::SHIFT), b"\x1b[Z");
        assert_eq!(enc(KeyCode::Esc, M::NONE), b"\x1b");
        let lnm = InputMode {
            lnm: true,
            ..Default::default()
        };
        assert_eq!(
            encode_key(&key(KeyCode::Enter, M::NONE), &lnm).unwrap(),
            b"\r\n"
        );
    }

    #[test]
    fn arrows_normal_and_app_cursor() {
        assert_eq!(enc(KeyCode::Up, M::NONE), b"\x1b[A");
        assert_eq!(enc(KeyCode::Left, M::NONE), b"\x1b[D");
        assert_eq!(
            encode_key(&key(KeyCode::Up, M::NONE), &app()).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(
            encode_key(&key(KeyCode::Home, M::NONE), &app()).unwrap(),
            b"\x1bOH"
        );
        assert_eq!(enc(KeyCode::Up, M::CONTROL), b"\x1b[1;5A");
        assert_eq!(
            encode_key(&key(KeyCode::Right, M::SHIFT), &app()).unwrap(),
            b"\x1b[1;2C"
        );
        assert_eq!(enc(KeyCode::End, M::NONE), b"\x1b[F");
    }

    #[test]
    fn tilde_keys() {
        assert_eq!(enc(KeyCode::Delete, M::NONE), b"\x1b[3~");
        assert_eq!(enc(KeyCode::Delete, M::CONTROL), b"\x1b[3;5~");
        assert_eq!(enc(KeyCode::PageUp, M::NONE), b"\x1b[5~");
        assert_eq!(enc(KeyCode::Insert, M::NONE), b"\x1b[2~");
    }

    #[test]
    fn function_keys() {
        assert_eq!(enc(KeyCode::F(1), M::NONE), b"\x1bOP");
        assert_eq!(enc(KeyCode::F(4), M::NONE), b"\x1bOS");
        assert_eq!(enc(KeyCode::F(1), M::SHIFT), b"\x1b[1;2P");
        assert_eq!(enc(KeyCode::F(5), M::NONE), b"\x1b[15~");
        assert_eq!(enc(KeyCode::F(10), M::NONE), b"\x1b[21~");
        assert_eq!(enc(KeyCode::F(12), M::NONE), b"\x1b[24~");
        assert_eq!(enc(KeyCode::F(12), M::SHIFT), b"\x1b[24;2~");
    }

    #[test]
    fn release_ignored() {
        let mut k = key(KeyCode::Char('a'), M::NONE);
        k.kind = KeyEventKind::Release;
        assert_eq!(encode_key(&k, &InputMode::default()), None);
    }

    #[test]
    fn paste_modes() {
        let off = InputMode::default();
        assert_eq!(encode_paste("a\nb\r\nc", &off), b"a\rb\rc");
        let on = InputMode {
            bracketed_paste: true,
            ..Default::default()
        };
        assert_eq!(encode_paste("ls\n", &on), b"\x1b[200~ls\n\x1b[201~");
        // Upaya injeksi: penutup bracket di dalam teks dibuang ESC-nya.
        assert_eq!(
            encode_paste("a\x1b[201~rm", &on),
            b"\x1b[200~a[201~rm\x1b[201~"
        );
    }

    #[test]
    fn focus() {
        assert_eq!(encode_focus(true, &InputMode::default()), None);
        let on = InputMode {
            focus_events: true,
            ..Default::default()
        };
        assert_eq!(encode_focus(true, &on).unwrap(), b"\x1b[I");
        assert_eq!(encode_focus(false, &on).unwrap(), b"\x1b[O");
    }

    fn mouse(kind: MouseEventKind, col: u16, row: u16, mods: M) -> MouseEvent {
        MouseEvent {
            kind,
            column: col,
            row,
            modifiers: mods,
        }
    }
    const AREA: (u16, u16, u16, u16) = (0, 0, 80, 24);

    #[test]
    fn sgr_mouse() {
        let m = InputMode {
            mouse: MouseMode::Drag,
            mouse_enc: MouseEnc::Sgr,
            ..Default::default()
        };
        let down = mouse(MouseEventKind::Down(MouseButton::Left), 4, 2, M::NONE);
        assert_eq!(
            encode_mouse(&down, AREA, &m),
            MouseAction::Send(b"\x1b[<0;5;3M".to_vec())
        );
        let up = mouse(MouseEventKind::Up(MouseButton::Left), 4, 2, M::NONE);
        assert_eq!(
            encode_mouse(&up, AREA, &m),
            MouseAction::Send(b"\x1b[<0;5;3m".to_vec())
        );
        let drag = mouse(MouseEventKind::Drag(MouseButton::Right), 0, 0, M::CONTROL);
        assert_eq!(
            encode_mouse(&drag, AREA, &m),
            MouseAction::Send(b"\x1b[<50;1;1M".to_vec())
        );
        let wheel = mouse(MouseEventKind::ScrollDown, 0, 0, M::NONE);
        assert_eq!(
            encode_mouse(&wheel, AREA, &m),
            MouseAction::Send(b"\x1b[<65;1;1M".to_vec())
        );
        // Moved diabaikan di mode Drag.
        let mv = mouse(MouseEventKind::Moved, 0, 0, M::NONE);
        assert_eq!(encode_mouse(&mv, AREA, &m), MouseAction::None);
    }

    #[test]
    fn click_mode_ignores_drag() {
        let m = InputMode {
            mouse: MouseMode::Click,
            mouse_enc: MouseEnc::Sgr,
            ..Default::default()
        };
        let drag = mouse(MouseEventKind::Drag(MouseButton::Left), 0, 0, M::NONE);
        assert_eq!(encode_mouse(&drag, AREA, &m), MouseAction::None);
    }

    #[test]
    fn x10_mouse_and_clamp() {
        let m = InputMode {
            mouse: MouseMode::Click,
            ..Default::default()
        };
        let down = mouse(MouseEventKind::Down(MouseButton::Left), 0, 0, M::NONE);
        assert_eq!(
            encode_mouse(&down, AREA, &m),
            MouseAction::Send(vec![0x1b, b'[', b'M', 32, 33, 33])
        );
        let up = mouse(MouseEventKind::Up(MouseButton::Left), 0, 0, M::NONE);
        assert_eq!(
            encode_mouse(&up, AREA, &m),
            MouseAction::Send(vec![0x1b, b'[', b'M', 35, 33, 33])
        );
        let far = mouse(MouseEventKind::Down(MouseButton::Left), 240, 0, M::NONE);
        assert_eq!(encode_mouse(&far, (0, 0, 300, 24), &m), MouseAction::None);
    }

    #[test]
    fn mouse_relative_to_area() {
        let m = InputMode {
            mouse: MouseMode::Click,
            mouse_enc: MouseEnc::Sgr,
            ..Default::default()
        };
        let ev = mouse(MouseEventKind::Down(MouseButton::Left), 12, 6, M::NONE);
        assert_eq!(
            encode_mouse(&ev, (10, 5, 20, 10), &m),
            MouseAction::Send(b"\x1b[<0;3;2M".to_vec())
        );
        let outside = mouse(MouseEventKind::Down(MouseButton::Left), 2, 2, M::NONE);
        assert_eq!(
            encode_mouse(&outside, (10, 5, 20, 10), &m),
            MouseAction::None
        );
    }

    #[test]
    fn wheel_without_mouse_mode() {
        let m = InputMode::default();
        let up = mouse(MouseEventKind::ScrollUp, 0, 0, M::NONE);
        assert_eq!(encode_mouse(&up, AREA, &m), MouseAction::Scroll(3));
        let alt = InputMode {
            alt_screen: true,
            alternate_scroll: true,
            ..Default::default()
        };
        let down = mouse(MouseEventKind::ScrollDown, 0, 0, M::NONE);
        assert_eq!(
            encode_mouse(&down, AREA, &alt),
            MouseAction::Send(b"\x1b[B\x1b[B\x1b[B".to_vec())
        );
    }
}
