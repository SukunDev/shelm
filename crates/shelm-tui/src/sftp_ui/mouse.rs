//! Mouse di pane SFTP (M34): klik memilih, double click membuka, roda
//! menggulung panel di bawah kursor, drag baris ke panel seberang menyalin,
//! dan path yang di-drop dari file manager (sebagai paste) diunggah.

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use shelm_ssh::files::Item;

use super::keys::{request_copy, sftp_browse_key};
use super::*;
use crate::app::App;
use crate::layout::PaneId;

/// Jarak maksimum dua klik agar dihitung double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Baris per langkah roda mouse.
const WHEEL: i32 = 3;

/// Panel dan indeks baris (`Panel::rows`) di posisi layar `(x, y)`.
/// Baris di bawah entri terakhir menghasilkan `None` untuk barisnya.
fn hit(v: &SftpView, x: u16, y: u16) -> Option<(usize, Option<usize>)> {
    hit_panels(&v.panels, v.show_hidden, x, y)
}

fn hit_panels(
    panels: &[Panel; 2],
    show_hidden: bool,
    x: u16,
    y: u16,
) -> Option<(usize, Option<usize>)> {
    (0..2).find_map(|side| {
        let p = &panels[side];
        let r = p.list_rect.get();
        if x < r.x || x >= r.right() || y < r.y || y >= r.bottom() {
            return None;
        }
        let row = p.offset.get() + (y - r.y) as usize;
        let n = p.rows(show_hidden).len();
        Some((side, (row < n).then_some(row)))
    })
}

/// Baris yang diklik kanan.
pub(crate) struct MenuTarget {
    pub side: usize,
    /// `None` = baris `..`.
    pub name: Option<String>,
    pub is_dir: bool,
    /// Jumlah item yang ditandai di panel itu.
    pub marked: usize,
}

/// Pilih baris bernama `name` (`None` = `..`) dan aktifkan panelnya; `false`
/// bila baris itu sudah tidak ada.
fn select_named(v: &mut SftpView, side: usize, name: Option<&str>) -> bool {
    let p = &v.panels[side];
    let pos = p.rows(v.show_hidden).iter().position(|r| match r {
        Row::Up => name.is_none(),
        Row::Entry(i) => name == Some(p.entries[*i].name.as_str()),
    });
    let Some(pos) = pos else { return false };
    v.panels[side].selected = pos;
    v.active = side;
    true
}

impl App {
    /// Pilih baris di `(x, y)` untuk menu klik kanan. `None` di luar baris,
    /// atau selama viewer, isian, atau konfirmasi terbuka.
    pub(crate) fn sftp_menu_target(&mut self, id: PaneId, x: u16, y: u16) -> Option<MenuTarget> {
        let v = self.sftp_view_mut(id)?;
        if v.viewer.is_some() || v.input.is_some() {
            return None;
        }
        let (side, row) = hit(v, x, y)?;
        let row = row?;
        v.active = side;
        v.drag_from = None;
        let p = &mut v.panels[side];
        p.selected = row;
        let (name, is_dir) = match p.rows(v.show_hidden).get(row)? {
            Row::Up => (None, true),
            Row::Entry(i) => (Some(p.entries[*i].name.clone()), p.entries[*i].is_dir),
        };
        Some(MenuTarget {
            side,
            name,
            is_dir,
            marked: p.marked.len(),
        })
    }

    pub(crate) fn sftp_select(&mut self, id: PaneId, side: usize, name: Option<&str>) -> bool {
        self.sftp_view_mut(id)
            .filter(|v| v.input.is_none() && v.viewer.is_none())
            .is_some_and(|v| select_named(v, side, name))
    }

    pub(crate) fn sftp_mouse(&mut self, id: PaneId, m: &MouseEvent) {
        let mut jobs = Vec::new();
        let mut flash: Option<(String, bool)> = None;
        {
            let Some(v) = self.sftp_view_mut(id) else {
                return;
            };
            if let Some(vw) = &mut v.viewer {
                match m.kind {
                    MouseEventKind::ScrollUp => vw.scroll_by(-WHEEL),
                    MouseEventKind::ScrollDown => vw.scroll_by(WHEEL),
                    _ => {}
                }
                jobs = super::jobs::viewer_jobs(vw);
            } else {
                // Mouse diabaikan selama ada input / konfirmasi terbuka, agar
                // pilihan tidak berubah di bawah dialog.
                if v.input.is_some() {
                    return;
                }
                mouse(v, m, &mut jobs, &mut flash);
            }
        }
        if let Some((msg, err)) = flash {
            self.flash(msg, err);
        }
        for j in jobs {
            self.run_job(id, j);
        }
    }

    /// Paste di mode browse: bila isinya path lokal yang ada (file / folder
    /// yang di-drop dari file manager), unggah ke folder panel remote.
    pub(crate) fn sftp_drop(&mut self, id: PaneId, text: &str) {
        let paths = parse_dropped(text);
        if paths.is_empty() {
            return;
        }
        let mut items = Vec::new();
        for p in &paths {
            let Ok(meta) = std::fs::metadata(p) else {
                return;
            };
            items.push(Item {
                path: p.clone(),
                is_dir: meta.is_dir(),
                size: if meta.is_dir() { 0 } else { meta.len() },
            });
        }
        let mut jobs = Vec::new();
        let mut flash: Option<(String, bool)> = None;
        {
            let Some(v) = self.sftp_view_mut(id) else {
                return;
            };
            v.active = LOCAL;
            request_copy(v, items, &mut jobs, &mut flash);
        }
        if let Some((msg, err)) = flash {
            self.flash(msg, err);
        }
        for j in jobs {
            self.run_job(id, j);
        }
    }
}

fn mouse(
    v: &mut SftpView,
    m: &MouseEvent,
    jobs: &mut Vec<Job>,
    flash: &mut Option<(String, bool)>,
) {
    let at = hit(v, m.column, m.row);
    match m.kind {
        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
            let side = at.map(|(s, _)| s).unwrap_or(v.active);
            let n = v.panels[side].rows(v.show_hidden).len() as i32;
            let d = if m.kind == MouseEventKind::ScrollUp {
                -WHEEL
            } else {
                WHEEL
            };
            let p = &mut v.panels[side];
            p.selected = (p.selected as i32 + d).clamp(0, (n - 1).max(0)) as usize;
        }
        MouseEventKind::Down(MouseButton::Left) => {
            let Some((side, row)) = at else { return };
            v.active = side;
            let Some(row) = row else { return };
            v.panels[side].selected = row;
            let now = Instant::now();
            let double = matches!(
                v.last_click,
                Some((t, s, r)) if s == side && r == row && now.duration_since(t) <= DOUBLE_CLICK
            );
            if double {
                v.last_click = None;
                v.drag_from = None;
                open_selected(v, jobs, flash);
            } else {
                v.last_click = Some((now, side, row));
                // `..` tidak bisa di-drag.
                let is_entry = matches!(
                    v.panels[side].rows(v.show_hidden).get(row),
                    Some(Row::Entry(_))
                );
                v.drag_from = is_entry.then_some(side);
            }
        }
        MouseEventKind::Up(MouseButton::Left) => {
            let Some(from) = v.drag_from.take() else {
                return;
            };
            // Dilepas di panel seberang: salin yang ditandai, atau baris
            // yang di-drag.
            if let Some((to, _)) = at
                && to != from
            {
                v.active = from;
                let items = v.panels[from].targets(v.show_hidden);
                request_copy(v, items, jobs, flash);
            }
        }
        _ => {}
    }
}

/// Double click: masuk direktori / naik, atau buka file di viewer.
fn open_selected(v: &mut SftpView, jobs: &mut Vec<Job>, flash: &mut Option<(String, bool)>) {
    let p = &v.panels[v.active];
    let is_file = match p.rows(v.show_hidden).get(p.selected) {
        Some(Row::Entry(i)) => !p.entries[*i].is_dir,
        _ => false,
    };
    let code = if is_file {
        KeyCode::Char('v')
    } else {
        KeyCode::Enter
    };
    sftp_browse_key(v, KeyEvent::from(code), jobs, flash);
}

/// Path dari teks yang di-drop: satu path per baris atau beberapa path dalam
/// satu baris, dengan kutip shell (`'a b'`, `"a b"`), escape (`a\ b`), atau
/// URI `file://`. Kosong bila ada bagian yang bukan path absolut.
pub(crate) fn parse_dropped(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        for tok in shell_words(line) {
            let path = match tok.strip_prefix("file://") {
                Some(rest) => {
                    // `file://host/path`: host (biasanya kosong) dibuang.
                    let rest = rest.find('/').map(|i| &rest[i..]).unwrap_or(rest);
                    percent_decode(rest)
                }
                None => tok,
            };
            if !path.starts_with('/') {
                return Vec::new();
            }
            out.push(path);
        }
    }
    out
}

/// Pecah satu baris seperti shell: spasi memisah kata, kecuali di dalam
/// kutip atau setelah `\`.
fn shell_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let mut quote: Option<char> = None;
    let mut it = line.chars();
    while let Some(c) = it.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(n) = it.next() {
                    cur.push(n);
                }
            }
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                has = true;
            }
            (None, '\\') => {
                if let Some(n) = it.next() {
                    cur.push(n);
                    has = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        words.push(cur);
    }
    words
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h << 4 | l);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_paths() {
        assert_eq!(parse_dropped("/home/u/a.txt"), ["/home/u/a.txt"]);
        assert_eq!(
            parse_dropped("'/home/u/my file.txt' /tmp/b\n/tmp/c\\ d"),
            ["/home/u/my file.txt", "/tmp/b", "/tmp/c d"]
        );
        assert_eq!(
            parse_dropped("file:///home/u/my%20file.txt\r\nfile://localhost/tmp/x"),
            ["/home/u/my file.txt", "/tmp/x"]
        );
        assert_eq!(parse_dropped("\"/tmp/q \\\"x\\\"\""), ["/tmp/q \"x\""]);
        // Teks biasa bukan drop.
        assert!(parse_dropped("hello world").is_empty());
        assert!(parse_dropped("/tmp/a relative").is_empty());
        assert!(parse_dropped("").is_empty());
    }

    #[test]
    fn hit_test_uses_offset_and_bounds() {
        let mut p = Panel::new(Fs::Local, "/srv".into());
        p.loading = false;
        p.entries = (0..30)
            .map(|i| FileEntry {
                name: format!("f{i:02}"),
                is_dir: false,
                is_link: false,
                size: 1,
                mtime: None,
                perms: None,
            })
            .collect();
        p.list_rect.set(ratatui::layout::Rect::new(1, 2, 40, 10));
        p.offset.set(5);
        let q = Panel::new(Fs::Local, "/".into());
        q.list_rect.set(ratatui::layout::Rect::new(42, 2, 40, 10));
        let panels = [p, q];
        // Baris layar 2 = baris pertama yang tampil = offset 5 (`..` ikut
        // dihitung sebagai baris 0).
        assert_eq!(hit_panels(&panels, false, 3, 2), Some((0, Some(5))));
        assert_eq!(hit_panels(&panels, false, 3, 11), Some((0, Some(14))));
        assert_eq!(hit_panels(&panels, false, 3, 12), None, "di luar daftar");
        // Panel kanan kosong: area kena, baris tidak.
        assert_eq!(hit_panels(&panels, false, 50, 3), Some((1, None)));
    }
}
