//! Viewer file read-only untuk pane SFTP (M18): teks atau hex dump, dengan
//! scroll dua arah dan pencarian.

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::textinput::LineInput;

/// Batas ukuran file yang dibuka viewer (sama dengan edit).
pub const VIEW_LIMIT: u64 = 10 * 1024 * 1024;

/// Byte per baris hex dump.
const HEX_ROW: usize = 16;
/// Lebar tab stop saat teks dirender.
const TAB: usize = 8;
/// Langkah geser horizontal.
const PAN: usize = 8;

enum Content {
    /// Baris teks yang sudah aman ditampilkan.
    Text(Vec<String>),
    /// Data mentah; baris hex dibangkitkan saat ditampilkan.
    Hex(Vec<u8>),
}

pub struct Viewer {
    pub name: String,
    pub size: u64,
    content: Content,
    /// Baris teratas yang tampil.
    pub top: usize,
    /// Kolom pertama yang tampil (geser horizontal).
    pub left: usize,
    /// Isian pencarian yang sedang diketik.
    pub search: Option<LineInput>,
    /// Kata yang terakhir dicari.
    pub query: String,
    /// Baris hasil pencarian terakhir.
    pub hit: Option<usize>,
    /// Pesan singkat di baris status (mis. tidak ditemukan).
    pub note: Option<String>,
    /// Tinggi area isi saat terakhir digambar (untuk PgUp/PgDn).
    page: Cell<usize>,
}

/// Hasil tombol di viewer.
#[derive(Debug, PartialEq, Eq)]
pub enum ViewKey {
    Handled,
    Close,
}

/// Teks → baris aman untuk TUI: UTF-8 lossy, CR di akhir baris dibuang, tab
/// diekspansi, karakter kontrol (termasuk ESC) diganti `·`.
pub fn text_lines(data: &[u8]) -> Vec<String> {
    let s = String::from_utf8_lossy(data);
    let mut out: Vec<String> = s
        .split('\n')
        .map(|l| sanitize(l.strip_suffix('\r').unwrap_or(l)))
        .collect();
    // Newline di akhir file tidak membuat baris kosong tambahan.
    if out.len() > 1 && out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

fn sanitize(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut col = 0;
    for c in line.chars() {
        match c {
            '\t' => {
                let n = TAB - col % TAB;
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            }
            c if c.is_control() => {
                out.push('·');
                col += 1;
            }
            c => {
                out.push(c);
                col += 1;
            }
        }
    }
    out
}

/// Satu baris hex dump gaya `xxd`: offset, 16 byte hex, kolom ASCII.
pub fn hex_line(data: &[u8], row: usize) -> String {
    let start = row * HEX_ROW;
    let chunk = &data[start.min(data.len())..(start + HEX_ROW).min(data.len())];
    let mut hex = String::with_capacity(HEX_ROW * 3 + 1);
    for i in 0..HEX_ROW {
        if i == HEX_ROW / 2 {
            hex.push(' ');
        }
        match chunk.get(i) {
            Some(b) => hex.push_str(&format!("{b:02x} ")),
            None => hex.push_str("   "),
        }
    }
    let ascii: String = chunk
        .iter()
        .map(|&b| {
            if (0x20..0x7f).contains(&b) {
                b as char
            } else {
                '.'
            }
        })
        .collect();
    format!("{start:08x}  {hex} {ascii}")
}

impl Viewer {
    /// Biner (ada NUL di 8 KiB pertama) ditampilkan sebagai hex dump.
    pub fn new(name: String, data: Vec<u8>, binary: bool) -> Self {
        let size = data.len() as u64;
        let content = if binary {
            Content::Hex(data)
        } else {
            Content::Text(text_lines(&data))
        };
        Self {
            name,
            size,
            content,
            top: 0,
            left: 0,
            search: None,
            query: String::new(),
            hit: None,
            note: None,
            page: Cell::new(20),
        }
    }

    pub fn is_hex(&self) -> bool {
        matches!(self.content, Content::Hex(_))
    }

    pub fn line_count(&self) -> usize {
        match &self.content {
            Content::Text(l) => l.len(),
            Content::Hex(d) => d.len().div_ceil(HEX_ROW).max(1),
        }
    }

    /// Baris ke-`i` (tanpa geser horizontal).
    pub fn line(&self, i: usize) -> String {
        match &self.content {
            Content::Text(l) => l.get(i).cloned().unwrap_or_default(),
            Content::Hex(d) => hex_line(d, i),
        }
    }

    /// Baris-baris yang tampil di area setinggi `height`, sudah digeser
    /// sebanyak `left` kolom. Mencatat tinggi untuk PgUp/PgDn.
    pub fn visible(&self, height: usize) -> Vec<(usize, String)> {
        self.page.set(height.max(1));
        let end = (self.top + height).min(self.line_count());
        (self.top..end)
            .map(|i| (i, self.line(i).chars().skip(self.left).collect()))
            .collect()
    }

    fn max_top(&self) -> usize {
        self.line_count().saturating_sub(self.page.get())
    }

    /// Gulir `delta` baris (negatif = ke atas), untuk roda mouse.
    pub fn scroll_by(&mut self, delta: i32) {
        let top = (self.top as i64 + delta as i64).max(0) as usize;
        self.scroll_to(top);
    }

    fn scroll_to(&mut self, top: usize) {
        self.top = top.min(self.max_top());
    }

    /// Cari `query` (tanpa membedakan huruf besar/kecil) mulai dari baris
    /// setelah / sebelum hasil terakhir, berputar ke awal / akhir.
    pub fn find(&mut self, forward: bool) {
        self.note = None;
        if self.query.is_empty() {
            return;
        }
        let n = self.line_count();
        let from = self.hit.unwrap_or(if forward {
            self.top.wrapping_sub(1)
        } else {
            self.top
        });
        let found = match &self.content {
            Content::Text(lines) => {
                let q = self.query.to_lowercase();
                (1..=n)
                    .map(|k| {
                        if forward {
                            (from.wrapping_add(k)) % n
                        } else {
                            (from + n - k % n) % n
                        }
                    })
                    .find(|&i| lines[i].to_lowercase().contains(&q))
            }
            Content::Hex(data) => {
                // Di mode hex, cari urutan byte teks yang sama persis.
                let q = self.query.as_bytes();
                let hits: Vec<usize> = data
                    .windows(q.len())
                    .enumerate()
                    .filter(|(_, w)| *w == q)
                    .map(|(off, _)| off / HEX_ROW)
                    .collect();
                let next = if forward {
                    hits.iter()
                        .find(|&&r| r > from || from == usize::MAX)
                        .or(hits.first())
                } else {
                    hits.iter().rev().find(|&&r| r < from).or(hits.last())
                };
                next.copied()
            }
        };
        match found {
            Some(i) => {
                self.hit = Some(i);
                // Hasil diletakkan di sepertiga atas bila memungkinkan.
                let third = self.page.get() / 3;
                self.scroll_to(i.saturating_sub(third));
            }
            None => {
                // Query panjang dipotong agar catatan muat di baris status.
                let q = crate::ui::hosts::ellipsize(&self.query, 30);
                self.note = Some(format!("No match for \"{q}\""));
            }
        }
    }

    pub fn key(&mut self, k: &KeyEvent) -> ViewKey {
        if let Some(input) = &mut self.search {
            match k.code {
                KeyCode::Esc => self.search = None,
                KeyCode::Enter => {
                    self.query = input.text().to_string();
                    self.search = None;
                    self.hit = None;
                    self.find(true);
                }
                _ => {
                    input.handle_key(k);
                }
            }
            return ViewKey::Handled;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let page = self.page.get();
        self.note = None;
        match k.code {
            KeyCode::Char('q') | KeyCode::Esc | KeyCode::F(3) => return ViewKey::Close,
            KeyCode::Char('j') | KeyCode::Down => self.scroll_to(self.top + 1),
            KeyCode::Char('k') | KeyCode::Up => self.top = self.top.saturating_sub(1),
            KeyCode::Char('d') if ctrl => self.scroll_to(self.top + page / 2),
            KeyCode::Char('u') if ctrl => self.top = self.top.saturating_sub(page / 2),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_to(self.top + page),
            KeyCode::PageUp | KeyCode::Char('b') => self.top = self.top.saturating_sub(page),
            KeyCode::Char('g') | KeyCode::Home => self.top = 0,
            KeyCode::Char('G') | KeyCode::End => self.top = self.max_top(),
            KeyCode::Char('l') | KeyCode::Right => self.left += PAN,
            KeyCode::Char('h') | KeyCode::Left => self.left = self.left.saturating_sub(PAN),
            KeyCode::Char('0') => self.left = 0,
            KeyCode::Char('/') => self.search = Some(LineInput::default()),
            KeyCode::Char('n') => self.find(true),
            KeyCode::Char('N') => self.find(false),
            _ => {}
        }
        ViewKey::Handled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(v: &mut Viewer, code: KeyCode) -> ViewKey {
        v.key(&KeyEvent::from(code))
    }

    fn typed(v: &mut Viewer, s: &str) {
        for c in s.chars() {
            press(v, KeyCode::Char(c));
        }
    }

    #[test]
    fn text_is_made_safe() {
        assert_eq!(
            text_lines(b"a\tb\r\n\x1b[31mred\x07\nlast\n"),
            ["a       b", "·[31mred·", "last"]
        );
        assert_eq!(text_lines(b""), [""]);
        // UTF-8 rusak tidak panik.
        assert_eq!(text_lines(b"caf\xff"), ["caf\u{fffd}"]);
    }

    #[test]
    fn hex_dump_layout() {
        let data: Vec<u8> = (0u8..20).chain(*b"Hi").collect();
        assert_eq!(
            hex_line(&data, 0),
            "00000000  00 01 02 03 04 05 06 07  08 09 0a 0b 0c 0d 0e 0f  ................"
        );
        assert_eq!(
            hex_line(&data, 1),
            "00000010  10 11 12 13 48 69                                 ....Hi"
        );
        let v = Viewer::new("x.bin".into(), data, true);
        assert!(v.is_hex());
        assert_eq!(v.line_count(), 2);
    }

    #[test]
    fn scroll_and_pan_are_clamped() {
        let text: String = (0..100).map(|i| format!("line {i}\n")).collect();
        let mut v = Viewer::new("t".into(), text.into_bytes(), false);
        assert_eq!(v.visible(10).len(), 10);
        press(&mut v, KeyCode::PageDown);
        assert_eq!(v.top, 10);
        press(&mut v, KeyCode::Char('G'));
        assert_eq!(v.top, 90);
        press(&mut v, KeyCode::Char('j'));
        assert_eq!(v.top, 90, "tidak melewati akhir");
        press(&mut v, KeyCode::Char('g'));
        press(&mut v, KeyCode::Char('k'));
        assert_eq!(v.top, 0);
        press(&mut v, KeyCode::Char('l'));
        assert_eq!(v.visible(1)[0].1, "");
        press(&mut v, KeyCode::Char('h'));
        assert_eq!(v.visible(1)[0].1, "line 0");
        assert_eq!(press(&mut v, KeyCode::Char('q')), ViewKey::Close);
    }

    #[test]
    fn search_text_wraps_and_reports_missing() {
        let text: String = (0..50)
            .map(|i| {
                if i % 20 == 5 {
                    "Needle\n".to_string()
                } else {
                    format!("{i}\n")
                }
            })
            .collect();
        let mut v = Viewer::new("t".into(), text.into_bytes(), false);
        v.visible(10);
        press(&mut v, KeyCode::Char('/'));
        typed(&mut v, "needle");
        press(&mut v, KeyCode::Enter);
        assert_eq!(v.hit, Some(5));
        press(&mut v, KeyCode::Char('n'));
        assert_eq!(v.hit, Some(25));
        press(&mut v, KeyCode::Char('n'));
        assert_eq!(v.hit, Some(45));
        press(&mut v, KeyCode::Char('n'));
        assert_eq!(v.hit, Some(5), "berputar ke awal");
        press(&mut v, KeyCode::Char('N'));
        assert_eq!(v.hit, Some(45));
        press(&mut v, KeyCode::Char('/'));
        typed(&mut v, "zzz");
        press(&mut v, KeyCode::Enter);
        assert_eq!(v.note.as_deref(), Some("No match for \"zzz\""));
        // Esc saat mengetik pencarian hanya membatalkan pencarian.
        press(&mut v, KeyCode::Char('/'));
        assert_eq!(press(&mut v, KeyCode::Esc), ViewKey::Handled);
        assert!(v.search.is_none());
    }

    #[test]
    fn search_in_hex_finds_byte_row() {
        let mut data = vec![0u8; 64];
        data[40..43].copy_from_slice(b"ELF");
        let mut v = Viewer::new("b".into(), data, true);
        v.visible(2);
        v.query = "ELF".into();
        v.find(true);
        assert_eq!(v.hit, Some(2));
    }
}
