//! Copy mode (`^a [`): navigasi history ala vim, pilih teks, salin ke
//! clipboard lewat OSC 52 (bekerja walau shelm berjalan di dalam SSH/tmux).

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use shelm_term::GridPos;

use crate::app::App;
use crate::layout::PaneId;

pub struct CopyState {
    pub pane: PaneId,
    pub cursor: GridPos,
    /// Titik awal seleksi (`v`).
    pub anchor: Option<GridPos>,
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Tulis ke clipboard desktop lewat program yang tersedia. Dilewati bila
/// shelm berjalan di dalam SSH (clipboard-nya milik mesin lain) atau
/// `SHELM_NO_LOCAL_CLIPBOARD` di-set.
fn local_clipboard(text: &str) {
    use std::env::var_os;
    if var_os("SSH_CONNECTION").is_some() || var_os("SHELM_NO_LOCAL_CLIPBOARD").is_some() {
        return;
    }
    let mut cmds: Vec<(&str, &[&str])> = Vec::new();
    if var_os("WAYLAND_DISPLAY").is_some() {
        cmds.push(("wl-copy", &[]));
    }
    if var_os("DISPLAY").is_some() {
        cmds.push(("xclip", &["-selection", "clipboard"]));
        cmds.push(("xsel", &["--clipboard", "--input"]));
    }
    if cmds.is_empty() {
        return;
    }
    let text = text.to_string();
    std::thread::spawn(move || {
        use std::io::Write;
        use std::process::{Command, Stdio};
        for (cmd, args) in cmds {
            let Ok(mut child) = Command::new(cmd)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            else {
                continue;
            };
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            return;
        }
    });
}

/// Escape sequence OSC 52 untuk menyalin `text` ke clipboard host terminal.
pub fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", base64(text.as_bytes()))
}

impl App {
    /// Salin ke clipboard: OSC 52 ke host terminal, plus `wl-copy`/`xclip`/`xsel`
    /// bila shelm berjalan di desktop lokal (untuk terminal tanpa OSC 52).
    pub(crate) fn copy_to_clipboard(&mut self, text: &str) {
        self.clipboard_out.push(osc52(text));
        local_clipboard(text);
    }

    pub(crate) fn enter_copy_mode(&mut self) {
        let Some(tab) = self.active_tab() else { return };
        let Some(pane) = tab.focused() else { return };
        let Some(s) = pane.session() else { return };
        self.copy = Some(CopyState {
            pane: pane.id,
            cursor: s.backend.cursor(),
            anchor: None,
        });
    }

    /// Seleksi ternormalisasi (awal, akhir) untuk digambar.
    pub(crate) fn copy_selection(&self) -> Option<(GridPos, GridPos)> {
        let c = self.copy.as_ref()?;
        let a = c.anchor?;
        Some(if a <= c.cursor {
            (a, c.cursor)
        } else {
            (c.cursor, a)
        })
    }

    pub(crate) fn copy_mode_key(&mut self, k: KeyEvent) {
        let Some(copy) = &self.copy else { return };
        let pane_id = copy.pane;
        let Some(backend) = self
            .active_tab()
            .and_then(|t| t.pane(pane_id))
            .and_then(|p| p.session())
            .map(|s| s.backend.clone())
        else {
            self.copy = None;
            return;
        };
        let (cols, rows) = backend.size();
        let top = -(backend.history_len() as i32);
        let bottom = rows as i32 - 1;
        let half = (rows as i32 / 2).max(1);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let Some(c) = self.copy.as_mut() else { return };
        let (mut line, mut col) = (c.cursor.0, c.cursor.1 as i32);
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.copy = None;
                backend.scroll(0);
                return;
            }
            KeyCode::Char('u') if ctrl => line -= half,
            KeyCode::Char('d') if ctrl => line += half,
            KeyCode::Char('h') | KeyCode::Left => col -= 1,
            KeyCode::Char('l') | KeyCode::Right => col += 1,
            KeyCode::Char('k') | KeyCode::Up => line -= 1,
            KeyCode::Char('j') | KeyCode::Down => line += 1,
            KeyCode::Char('0') | KeyCode::Home => col = 0,
            KeyCode::Char('$') | KeyCode::End => col = cols as i32 - 1,
            KeyCode::Char('g') => (line, col) = (top, 0),
            KeyCode::Char('G') => line = bottom,
            KeyCode::PageUp => line -= half,
            KeyCode::PageDown => line += half,
            KeyCode::Char('v') | KeyCode::Char(' ') => {
                c.anchor = if c.anchor.is_some() {
                    None
                } else {
                    Some(c.cursor)
                };
            }
            KeyCode::Char('V') => {
                c.anchor = Some((line, 0));
                col = cols as i32 - 1;
            }
            KeyCode::Char('y') | KeyCode::Enter => {
                let Some(anchor) = c.anchor else { return };
                let text = backend.text(anchor, c.cursor);
                self.copy = None;
                backend.scroll(0);
                let n = text.chars().count();
                self.copy_to_clipboard(&text);
                self.flash(
                    format!("{} copied", crate::plural(n, "character", "")),
                    false,
                );
                return;
            }
            _ => return,
        }
        line = line.clamp(top, bottom);
        col = col.clamp(0, cols as i32 - 1);
        c.cursor = (line, col as u16);
        // Gulir viewport agar kursor copy terlihat.
        let row = line + backend.display_offset() as i32;
        if row < 0 {
            backend.scroll(-row);
        } else if row >= rows as i32 {
            backend.scroll(-(row - rows as i32 + 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64("halo ✓".as_bytes()), "aGFsbyDinJM=");
        assert_eq!(osc52("hi"), "\x1b]52;c;aGk=\x07");
    }
}
