//! Seleksi teks dengan mouse di pane terminal:
//! drag memilih lalu otomatis menyalin, klik 2× memilih kata, klik 3× satu baris.
//!
//! Aktif bila aplikasi remote tidak memakai mouse (shell, `less` biasa), atau
//! selalu bila `Shift` ditahan (vim `mouse=a`, htop, tmux).

use std::time::{Duration, Instant};

use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use shelm_term::{GridPos, MouseMode, TerminalBackend};

use crate::app::App;
use crate::layout::PaneId;

const MULTI_CLICK: Duration = Duration::from_millis(400);

pub struct MouseSel {
    pub pane: PaneId,
    pub anchor: GridPos,
    pub cursor: GridPos,
    /// Tombol masih ditekan (sedang drag).
    pub dragging: bool,
    /// Ada pergerakan sejak klik; klik biasa tanpa drag tidak menyalin.
    pub moved: bool,
}

impl MouseSel {
    pub fn range(&self) -> (GridPos, GridPos) {
        if self.anchor <= self.cursor {
            (self.anchor, self.cursor)
        } else {
            (self.cursor, self.anchor)
        }
    }
}

/// Riwayat klik untuk deteksi klik ganda/tiga.
pub struct LastClick {
    at: Instant,
    pane: PaneId,
    pos: GridPos,
    count: u8,
}

/// Karakter pemisah kata. `. / - _ : @ ~` sengaja bukan pemisah supaya
/// path, URL, IP, dan `user@host` terpilih utuh.
fn is_word_char(s: &str) -> bool {
    // `text()` memangkas spasi, jadi sel kosong terbaca "".
    !s.is_empty()
        && s.chars()
            .all(|c| !c.is_whitespace() && !"\"'`()[]{}<>|│,;=".contains(c))
}

fn word_at(backend: &dyn TerminalBackend, (line, col): GridPos) -> (GridPos, GridPos) {
    let cols = backend.size().0;
    let cell = |c: u16| backend.text((line, c), (line, c));
    if !is_word_char(&cell(col)) {
        return ((line, col), (line, col));
    }
    let mut a = col;
    while a > 0 && is_word_char(&cell(a - 1)) {
        a -= 1;
    }
    let mut b = col;
    while b + 1 < cols && is_word_char(&cell(b + 1)) {
        b += 1;
    }
    ((line, a), (line, b))
}

impl App {
    /// Proses event mouse untuk seleksi. `true` bila event dipakai shelm
    /// (tidak diteruskan ke server).
    pub(crate) fn mouse_select(&mut self, m: &MouseEvent, id: PaneId, r: Rect) -> bool {
        let Some(backend) = self
            .active_tab()
            .and_then(|t| t.pane(id))
            .and_then(|p| p.session())
            .map(|s| s.backend.clone())
        else {
            return false;
        };
        let (cols, rows) = backend.size();
        let offset = backend.display_offset() as i32;
        let to_grid = |col: u16, row: u16| -> GridPos {
            let row = (row.saturating_sub(r.y) as i32).min(rows as i32 - 1);
            let col = col.saturating_sub(r.x).min(cols.saturating_sub(1));
            (row - offset, col)
        };
        let ours = backend.input_mode().mouse == MouseMode::Off
            || m.modifiers.contains(KeyModifiers::SHIFT);

        match m.kind {
            MouseEventKind::Down(MouseButton::Left) if ours => {
                let pos = to_grid(m.column, m.row);
                let now = Instant::now();
                let count = match &self.last_click {
                    Some(c)
                        if c.pane == id
                            && c.pos == pos
                            && now.duration_since(c.at) < MULTI_CLICK =>
                    {
                        c.count % 3 + 1
                    }
                    _ => 1,
                };
                self.last_click = Some(LastClick {
                    at: now,
                    pane: id,
                    pos,
                    count,
                });
                let (anchor, cursor) = match count {
                    2 => word_at(backend.as_ref(), pos),
                    3 => ((pos.0, 0), (pos.0, cols.saturating_sub(1))),
                    _ => (pos, pos),
                };
                self.mouse_sel = Some(MouseSel {
                    pane: id,
                    anchor,
                    cursor,
                    dragging: true,
                    moved: count > 1,
                });
                if count > 1 {
                    self.copy_mouse_selection();
                }
                true
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                let Some(sel) = self.mouse_sel.as_mut().filter(|s| s.dragging) else {
                    return false;
                };
                if sel.pane != id {
                    return true;
                }
                // Drag melewati tepi atas/bawah pane menggulir history.
                if m.row < r.y {
                    backend.scroll(1);
                } else if m.row >= r.bottom() {
                    backend.scroll(-1);
                }
                let offset = backend.display_offset() as i32;
                let row = (m.row.clamp(r.y, r.bottom().saturating_sub(1)) - r.y) as i32;
                let col = m.column.clamp(r.x, r.right().saturating_sub(1)) - r.x;
                let pos = (row - offset, col.min(cols.saturating_sub(1)));
                if pos != sel.cursor {
                    sel.cursor = pos;
                    sel.moved = true;
                }
                true
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let Some(sel) = self.mouse_sel.as_mut().filter(|s| s.dragging) else {
                    return false;
                };
                sel.dragging = false;
                if sel.moved {
                    if self.last_click.as_ref().is_some_and(|c| c.count == 1) {
                        self.copy_mouse_selection();
                    }
                } else {
                    // Klik biasa: hapus seleksi.
                    self.mouse_sel = None;
                }
                true
            }
            _ => false,
        }
    }

    fn copy_mouse_selection(&mut self) {
        let Some(sel) = &self.mouse_sel else { return };
        let (a, b) = sel.range();
        let Some(text) = self
            .active_tab()
            .and_then(|t| t.pane(sel.pane))
            .and_then(|p| p.session())
            .map(|s| s.backend.text(a, b))
        else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let n = text.chars().count();
        self.copy_to_clipboard(&text);
        self.flash(
            format!("{} copied", crate::plural(n, "character", "")),
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_chars_keep_paths_and_hosts_whole() {
        for s in ["a", "/", ".", "-", "_", ":", "@", "~", "é"] {
            assert!(is_word_char(s), "{s:?}");
        }
        for s in ["", " ", "\"", "'", "(", ")", "[", "<", "|", ",", ";", "="] {
            assert!(!is_word_char(s), "{s:?}");
        }
    }
}
