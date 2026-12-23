//! Viewer file read-only untuk pane SFTP (M18): teks atau hex dump, dengan
//! scroll dua arah, pencarian, dan word wrap (M35).
//!
//! File sampai [`VIEW_LIMIT`] dimuat penuh. File yang lebih besar (sampai
//! [`PAGED_LIMIT`]) dibuka *paged* (M35): isi dibaca per chunk [`CHUNK`] dan
//! disimpan di cache kecil; untuk teks, indeks awal baris (satu titik tiap
//! [`CHECKPOINT`] baris) dibangun di latar. Viewer tidak menjalankan I/O
//! sendiri: kebutuhannya dikumpulkan di [`Viewer::take_requests`] dan hasilnya
//! dimasukkan lewat `on_*`.

use std::cell::Cell;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use shelm_ssh::files::Fs;
use unicode_width::UnicodeWidthChar;

use crate::textinput::LineInput;

/// Batas ukuran file yang dimuat penuh (sama dengan edit).
pub const VIEW_LIMIT: u64 = 10 * 1024 * 1024;
/// Batas ukuran file yang dibuka paged.
pub const PAGED_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
/// Ukuran satu chunk baca untuk mode paged.
pub const CHUNK: u64 = 1024 * 1024;
/// Satu titik indeks tiap sekian baris.
pub const CHECKPOINT: usize = 256;
/// Jumlah chunk yang disimpan di cache.
const CACHE_CHUNKS: usize = 8;
/// Baris yang lebih panjang dipotong saat ditampilkan (byte).
const MAX_LINE: usize = 64 * 1024;

/// Byte per baris hex dump.
const HEX_ROW: usize = 16;
/// Lebar tab stop saat teks dirender.
const TAB: usize = 8;
/// Langkah geser horizontal.
const PAN: usize = 8;

static NEXT_GEN: AtomicU64 = AtomicU64::new(1);

enum Content {
    /// Baris teks yang sudah aman ditampilkan.
    Text(Vec<String>),
    /// Data mentah; baris hex dibangkitkan saat ditampilkan.
    Hex(Vec<u8>),
    /// File besar yang dibaca per chunk.
    Paged(Paged),
}

struct Paged {
    fs: Fs,
    path: String,
    binary: bool,
    /// Offset awal baris ke-`k * CHECKPOINT`.
    checkpoints: Vec<u64>,
    /// Baris yang sudah diketahui (bertambah selama indeks dibangun).
    lines: usize,
    /// Byte yang sudah diindeks.
    indexed: u64,
    index_done: bool,
    index_started: bool,
    cache: VecDeque<(u64, Arc<Vec<u8>>)>,
    pending: HashSet<u64>,
    /// Pesan error baca terakhir.
    error: Option<String>,
}

/// I/O yang dibutuhkan viewer paged; dijalankan oleh pane SFTP.
#[derive(Debug, Clone)]
pub enum ViewReq {
    Chunk(u64),
    Index,
    Search {
        query: String,
        from: Option<usize>,
        forward: bool,
    },
}

/// Satu baris layar dari [`Viewer::visible`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisRow {
    /// Nomor baris (0-based) di file.
    pub line: usize,
    /// Bagian pertama baris (baris lanjutan wrap = `false`).
    pub first: bool,
    pub text: String,
    /// Isi belum terbaca (mode paged).
    pub loading: bool,
}

pub struct Viewer {
    pub name: String,
    pub size: u64,
    content: Content,
    /// Penanda viewer, agar hasil I/O untuk viewer yang sudah ditutup
    /// diabaikan.
    pub generation: u64,
    /// Baris teratas yang tampil.
    pub top: usize,
    /// Kolom pertama yang tampil (geser horizontal).
    pub left: usize,
    /// Bungkus baris panjang sesuai lebar layar.
    pub wrap: bool,
    /// Isian pencarian yang sedang diketik.
    pub search: Option<LineInput>,
    /// Kata yang terakhir dicari.
    pub query: String,
    /// Baris hasil pencarian terakhir.
    pub hit: Option<usize>,
    /// Pesan singkat di baris status (mis. tidak ditemukan).
    pub note: Option<String>,
    /// Pencarian latar sedang berjalan (mode paged).
    pub searching: bool,
    /// Tinggi area isi saat terakhir digambar (untuk PgUp/PgDn).
    page: Cell<usize>,
    requests: Vec<ViewReq>,
    /// Dinyalakan saat viewer ditutup; job latar berhenti.
    cancel: Arc<AtomicBool>,
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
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
    hex_row(chunk, start as u64)
}

fn hex_row(chunk: &[u8], start: u64) -> String {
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

/// Potong `s` menjadi bagian selebar paling banyak `width` kolom layar.
pub fn wrap_line(s: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw > width && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            w = 0;
        }
        cur.push(c);
        w += cw;
    }
    if !cur.is_empty() || out.is_empty() {
        out.push(cur);
    }
    out
}

/// Hasil scan indeks satu potong file: titik indeks baru dan jumlah baris.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IndexStep {
    pub checkpoints: Vec<u64>,
    /// Jumlah baris yang sudah dimulai sampai akhir potongan ini.
    pub lines: usize,
}

/// Lanjutkan indeks dengan `buf` yang dimulai di offset `base`. `lines` =
/// baris yang sudah dimulai sebelum `buf` (minimal 1: baris pertama).
pub fn index_chunk(buf: &[u8], base: u64, mut lines: usize, size: u64) -> IndexStep {
    let mut checkpoints = Vec::new();
    for (i, &b) in buf.iter().enumerate() {
        if b == b'\n' {
            let start = base + i as u64 + 1;
            if start < size {
                if lines.is_multiple_of(CHECKPOINT) {
                    checkpoints.push(start);
                }
                lines += 1;
            }
        }
    }
    IndexStep { checkpoints, lines }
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
        Self::with_content(name, size, content)
    }

    /// File besar: isi dibaca per chunk saat dibutuhkan.
    pub fn paged(name: String, size: u64, binary: bool, fs: Fs, path: String) -> Self {
        let mut v = Self::with_content(
            name,
            size,
            Content::Paged(Paged {
                fs,
                path,
                binary,
                checkpoints: vec![0],
                lines: 1,
                indexed: 0,
                index_done: binary,
                index_started: binary,
                cache: VecDeque::new(),
                pending: HashSet::new(),
                error: None,
            }),
        );
        v.pump();
        v
    }

    fn with_content(name: String, size: u64, content: Content) -> Self {
        Self {
            name,
            size,
            content,
            generation: NEXT_GEN.fetch_add(1, Ordering::Relaxed),
            top: 0,
            left: 0,
            wrap: false,
            search: None,
            query: String::new(),
            hit: None,
            note: None,
            searching: false,
            page: Cell::new(20),
            requests: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_hex(&self) -> bool {
        match &self.content {
            Content::Hex(_) => true,
            Content::Paged(p) => p.binary,
            Content::Text(_) => false,
        }
    }

    /// Sumber file, token batal, dan status biner untuk job latar.
    pub fn source(&self) -> Option<(Fs, String, Arc<AtomicBool>, bool)> {
        match &self.content {
            Content::Paged(p) => {
                Some((p.fs.clone(), p.path.clone(), self.cancel.clone(), p.binary))
            }
            _ => None,
        }
    }

    /// Progres indeks dalam persen; `None` bila sudah selesai / tidak perlu.
    pub fn indexing(&self) -> Option<u8> {
        match &self.content {
            Content::Paged(p) if !p.index_done => {
                Some((p.indexed.saturating_mul(100) / self.size.max(1)).min(99) as u8)
            }
            _ => None,
        }
    }

    /// Error baca terakhir (mode paged).
    pub fn read_error(&self) -> Option<&str> {
        match &self.content {
            Content::Paged(p) => p.error.as_deref(),
            _ => None,
        }
    }

    pub fn line_count(&self) -> usize {
        match &self.content {
            Content::Text(l) => l.len(),
            Content::Hex(d) => d.len().div_ceil(HEX_ROW).max(1),
            Content::Paged(p) if p.binary => (self.size as usize).div_ceil(HEX_ROW).max(1),
            Content::Paged(p) => p.lines,
        }
    }

    /// Baris ke-`i` (tanpa geser horizontal); `None` bila isinya belum
    /// terbaca (mode paged).
    fn line_at(&self, i: usize) -> Option<String> {
        match &self.content {
            Content::Text(l) => Some(l.get(i).cloned().unwrap_or_default()),
            Content::Hex(d) => Some(hex_line(d, i)),
            Content::Paged(p) => self.paged_lines(p, i, 1).0.into_iter().next(),
        }
    }

    /// Baris `top..top+count` dari mode paged, sejauh chunk-nya ada di cache.
    /// Elemen kedua = chunk pertama yang masih dibutuhkan.
    fn paged_lines(&self, p: &Paged, top: usize, count: usize) -> (Vec<String>, Option<u64>) {
        let chunk = |c: u64| p.cache.iter().find(|(n, _)| *n == c).map(|(_, d)| d);
        let byte_at = |off: u64| -> Result<Option<u8>, u64> {
            if off >= self.size {
                return Ok(None);
            }
            let c = off / CHUNK;
            let d = chunk(c).ok_or(c)?;
            Ok(d.get((off % CHUNK) as usize).copied())
        };
        let mut out = Vec::new();
        if p.binary {
            for row in top..top + count {
                let start = (row * HEX_ROW) as u64;
                if start >= self.size.max(1) && row > 0 {
                    break;
                }
                let c = start / CHUNK;
                let Some(d) = chunk(c) else {
                    return (out, Some(c));
                };
                let s = (start % CHUNK) as usize;
                let e = (s + HEX_ROW).min(d.len());
                out.push(hex_row(&d[s.min(e)..e], start));
            }
            return (out, None);
        }
        let k = top / CHECKPOINT;
        let Some(&start) = p.checkpoints.get(k) else {
            return (out, None);
        };
        let mut skip = top - k * CHECKPOINT;
        let mut off = start;
        let mut line: Vec<u8> = Vec::new();
        loop {
            match byte_at(off) {
                Err(c) => return (out, Some(c)),
                Ok(None) => {
                    if skip == 0 && (!line.is_empty() || off == start || out.is_empty()) {
                        out.push(finish_line(&line));
                    }
                    return (out, None);
                }
                Ok(Some(b)) => {
                    off += 1;
                    if b == b'\n' {
                        if skip > 0 {
                            skip -= 1;
                        } else {
                            out.push(finish_line(&line));
                            if out.len() == count {
                                return (out, None);
                            }
                        }
                        line.clear();
                        // Baris yang belum terindeks tidak ditampilkan.
                        if off >= self.size {
                            return (out, None);
                        }
                    } else if skip == 0 && line.len() < MAX_LINE {
                        line.push(b);
                    }
                }
            }
        }
    }

    /// Baris layar yang tampil di area `height` × `width`, sudah digeser
    /// (`left`) atau dibungkus (`wrap`). Mencatat tinggi untuk PgUp/PgDn.
    pub fn visible(&self, height: usize, width: usize) -> Vec<VisRow> {
        self.page.set(height.max(1));
        let want = height.max(1);
        let (lines, missing) = match &self.content {
            Content::Paged(p) => self.paged_lines(p, self.top, want),
            _ => {
                let end = (self.top + want).min(self.line_count());
                (
                    (self.top..end)
                        .map(|i| self.line_at(i).unwrap_or_default())
                        .collect(),
                    None,
                )
            }
        };
        let wrap = self.wrap && !self.is_hex();
        let mut rows = Vec::new();
        for (k, text) in lines.into_iter().enumerate() {
            let line = self.top + k;
            if wrap {
                for (j, part) in wrap_line(&text, width).into_iter().enumerate() {
                    rows.push(VisRow {
                        line,
                        first: j == 0,
                        text: part,
                        loading: false,
                    });
                }
            } else {
                rows.push(VisRow {
                    line,
                    first: true,
                    text: text.chars().skip(self.left).collect(),
                    loading: false,
                });
            }
            if rows.len() >= want {
                rows.truncate(want);
                return rows;
            }
        }
        if missing.is_some() && rows.len() < want {
            rows.push(VisRow {
                line: self.top + rows.len(),
                first: true,
                text: String::new(),
                loading: true,
            });
        }
        rows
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
        self.pump();
    }

    /// Catat chunk / indeks yang dibutuhkan untuk layar sekarang.
    pub fn pump(&mut self) {
        let need = match &self.content {
            Content::Paged(p) => {
                let (_, missing) = self.paged_lines(p, self.top, self.page.get() + 1);
                let index = !p.index_started;
                Some((missing.filter(|c| !p.pending.contains(c)), index))
            }
            _ => None,
        };
        let Some((missing, index)) = need else {
            return;
        };
        if let Content::Paged(p) = &mut self.content {
            if index {
                p.index_started = true;
                self.requests.push(ViewReq::Index);
            }
            if let Some(c) = missing {
                p.pending.insert(c);
                self.requests.push(ViewReq::Chunk(c));
            }
        }
    }

    /// Ambil I/O yang perlu dijalankan.
    pub fn take_requests(&mut self) -> Vec<ViewReq> {
        std::mem::take(&mut self.requests)
    }

    /// Hasil baca satu chunk.
    pub fn on_chunk(&mut self, chunk: u64, data: Result<Vec<u8>, String>) {
        if let Content::Paged(p) = &mut self.content {
            p.pending.remove(&chunk);
            match data {
                Ok(d) => {
                    p.error = None;
                    p.cache.retain(|(n, _)| *n != chunk);
                    p.cache.push_back((chunk, Arc::new(d)));
                    while p.cache.len() > CACHE_CHUNKS {
                        p.cache.pop_front();
                    }
                }
                Err(e) => {
                    p.error = Some(e);
                    return;
                }
            }
        }
        self.pump();
    }

    /// Progres indeks dari job latar.
    pub fn on_index(&mut self, step: IndexStep, indexed: u64, done: bool) {
        if let Content::Paged(p) = &mut self.content {
            p.checkpoints.extend(step.checkpoints);
            p.lines = step.lines.max(1);
            p.indexed = indexed;
            p.index_done = done;
        }
        self.pump();
    }

    /// Hasil pencarian latar.
    pub fn on_found(&mut self, line: Option<usize>) {
        self.searching = false;
        self.found(line);
    }

    fn found(&mut self, line: Option<usize>) {
        match line {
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

    /// Cari `query` (tanpa membedakan huruf besar/kecil) mulai dari baris
    /// setelah / sebelum hasil terakhir, berputar ke awal / akhir.
    pub fn find(&mut self, forward: bool) {
        self.note = None;
        if self.query.is_empty() {
            return;
        }
        if let Content::Paged(_) = &self.content {
            self.searching = true;
            self.requests.push(ViewReq::Search {
                query: self.query.clone(),
                from: self.hit.or(if forward {
                    self.top.checked_sub(1)
                } else {
                    Some(self.top)
                }),
                forward,
            });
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
                pick_hit(&hits, (from != usize::MAX).then_some(from), forward)
            }
            Content::Paged(_) => unreachable!(),
        };
        self.found(found);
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
            KeyCode::Char('k') | KeyCode::Up => self.scroll_to(self.top.saturating_sub(1)),
            KeyCode::Char('d') if ctrl => self.scroll_to(self.top + page / 2),
            KeyCode::Char('u') if ctrl => self.scroll_to(self.top.saturating_sub(page / 2)),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_to(self.top + page),
            KeyCode::PageUp | KeyCode::Char('b') => self.scroll_to(self.top.saturating_sub(page)),
            KeyCode::Char('g') | KeyCode::Home => self.scroll_to(0),
            KeyCode::Char('G') | KeyCode::End => self.scroll_to(self.max_top()),
            KeyCode::Char('l') | KeyCode::Right if !self.wrap => self.left += PAN,
            KeyCode::Char('h') | KeyCode::Left if !self.wrap => {
                self.left = self.left.saturating_sub(PAN)
            }
            KeyCode::Char('0') => self.left = 0,
            KeyCode::Char('w') if !self.is_hex() => {
                self.wrap = !self.wrap;
                self.left = 0;
            }
            KeyCode::Char('/') => self.search = Some(LineInput::default()),
            KeyCode::Char('n') => self.find(true),
            KeyCode::Char('N') => self.find(false),
            _ => {}
        }
        ViewKey::Handled
    }
}

/// Teks baris paged → aman ditampilkan.
fn finish_line(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    sanitize(s.strip_suffix('\r').unwrap_or(&s))
}

/// Pilih hasil dari daftar baris yang cocok (urut naik): maju = pertama
/// setelah `from`, mundur = terakhir sebelum `from`, berputar bila tidak ada.
pub fn pick_hit(hits: &[usize], from: Option<usize>, forward: bool) -> Option<usize> {
    let next = match (forward, from) {
        (true, None) => hits.first(),
        (true, Some(f)) => hits.iter().find(|&&r| r > f).or(hits.first()),
        (false, None) => hits.last(),
        (false, Some(f)) => hits.iter().rev().find(|&&r| r < f).or(hits.last()),
    };
    next.copied()
}

/// Pencari berurutan untuk file besar: dipanggil per potongan, menghitung
/// baris, dan mencatat baris yang cocok di sekitar `from`.
pub struct Scanner {
    query: Vec<u8>,
    ignore_case: bool,
    hex: bool,
    from: Option<usize>,
    /// Sisa akhir potongan sebelumnya (untuk kecocokan lintas batas).
    tail: Vec<u8>,
    /// Offset file dari byte pertama `tail`.
    tail_off: u64,
    line: usize,
    first: Option<usize>,
    last: Option<usize>,
    after: Option<usize>,
    before: Option<usize>,
}

impl Scanner {
    pub fn new(query: &str, hex: bool, from: Option<usize>) -> Self {
        let ignore_case = !hex;
        let q = if ignore_case {
            query.as_bytes().to_ascii_lowercase()
        } else {
            query.as_bytes().to_vec()
        };
        Self {
            query: q,
            ignore_case,
            hex,
            from,
            tail: Vec::new(),
            tail_off: 0,
            line: 0,
            first: None,
            last: None,
            after: None,
            before: None,
        }
    }

    fn record(&mut self, line: usize) {
        if self.first.is_none() {
            self.first = Some(line);
        }
        self.last = Some(line);
        if let Some(f) = self.from {
            if line > f && self.after.is_none() {
                self.after = Some(line);
            }
            if line < f {
                self.before = Some(line);
            }
        }
    }

    /// Proses potongan berikutnya (berurutan dari awal file).
    pub fn feed(&mut self, buf: &[u8]) {
        let q = self.query.len();
        if q == 0 {
            return;
        }
        let mut data = std::mem::take(&mut self.tail);
        let base = self.tail_off;
        // Baris di awal `data` = baris di akhir potongan sebelumnya.
        let tail_len = data.len();
        let mut line_at_tail = self.line;
        // `self.line` sudah termasuk newline di `tail`; mundurkan.
        line_at_tail -= data.iter().filter(|&&b| b == b'\n').count();
        data.extend_from_slice(buf);
        if self.ignore_case {
            data.make_ascii_lowercase();
        }
        let mut line = line_at_tail;
        let mut last_hit_line = None;
        for i in 0..data.len() {
            if i + q <= data.len() && data[i..i + q] == self.query[..] && i + q > tail_len {
                let l = if self.hex {
                    ((base + i as u64) as usize) / HEX_ROW
                } else {
                    line
                };
                if last_hit_line != Some(l) {
                    self.record(l);
                    last_hit_line = Some(l);
                }
            }
            if data[i] == b'\n' {
                line += 1;
            }
        }
        self.line = line;
        let keep = (q - 1).min(data.len());
        self.tail_off = base + (data.len() - keep) as u64;
        self.tail = data[data.len() - keep..].to_vec();
    }

    /// Baris hasil sesuai arah pencarian, berputar ke awal / akhir bila
    /// tidak ada hasil setelah / sebelum `from`.
    pub fn result(&self, forward: bool) -> Option<usize> {
        match (forward, self.from) {
            (true, None) => self.first,
            (true, Some(_)) => self.after.or(self.first),
            (false, None) => self.last,
            (false, Some(_)) => self.before.or(self.last),
        }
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

    fn texts(rows: &[VisRow]) -> Vec<String> {
        rows.iter().map(|r| r.text.clone()).collect()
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
        assert_eq!(v.visible(10, 80).len(), 10);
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
        assert_eq!(v.visible(1, 80)[0].text, "");
        press(&mut v, KeyCode::Char('h'));
        assert_eq!(v.visible(1, 80)[0].text, "line 0");
        assert_eq!(press(&mut v, KeyCode::Char('q')), ViewKey::Close);
    }

    #[test]
    fn wrap_splits_by_display_width() {
        assert_eq!(wrap_line("abcdef", 4), ["abcd", "ef"]);
        assert_eq!(wrap_line("", 4), [""]);
        // Karakter lebar (2 kolom) tidak dipotong di tengah.
        assert_eq!(wrap_line("a你好b", 4), ["a你", "好b"]);
        let mut v = Viewer::new("t".into(), b"0123456789\nxy\n".to_vec(), false);
        press(&mut v, KeyCode::Char('w'));
        assert!(v.wrap);
        let rows = v.visible(10, 4);
        assert_eq!(texts(&rows), ["0123", "4567", "89", "xy"]);
        assert_eq!(
            rows.iter().map(|r| (r.line, r.first)).collect::<Vec<_>>(),
            [(0, true), (0, false), (0, false), (1, true)]
        );
        // Tinggi membatasi jumlah baris layar, bukan baris file.
        assert_eq!(v.visible(2, 4).len(), 2);
        // Geser horizontal mati saat wrap.
        press(&mut v, KeyCode::Char('l'));
        assert_eq!(v.left, 0);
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
        v.visible(10, 80);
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
        v.visible(2, 80);
        v.query = "ELF".into();
        v.find(true);
        assert_eq!(v.hit, Some(2));
    }

    /// Jalankan viewer paged dengan "I/O" sinkron dari `data`.
    fn serve(v: &mut Viewer, data: &[u8]) {
        for _ in 0..1000 {
            let reqs = v.take_requests();
            if reqs.is_empty() {
                return;
            }
            for r in reqs {
                match r {
                    ViewReq::Chunk(c) => {
                        let s = (c * CHUNK) as usize;
                        let e = (s + CHUNK as usize).min(data.len());
                        v.on_chunk(c, Ok(data[s.min(e)..e].to_vec()));
                    }
                    ViewReq::Index => {
                        let mut lines = 1;
                        let mut off = 0u64;
                        for part in data.chunks(CHUNK as usize) {
                            let step = index_chunk(part, off, lines, data.len() as u64);
                            lines = step.lines;
                            off += part.len() as u64;
                            v.on_index(step, off, off == data.len() as u64);
                        }
                    }
                    ViewReq::Search {
                        query,
                        from,
                        forward,
                    } => {
                        let mut s = Scanner::new(&query, v.is_hex(), from);
                        for part in data.chunks(1000) {
                            s.feed(part);
                        }
                        v.on_found(s.result(forward));
                    }
                }
            }
        }
        panic!("request tidak berhenti");
    }

    fn big_text(lines: usize) -> Vec<u8> {
        (0..lines)
            .flat_map(|i| format!("line {i:06} {}\n", "x".repeat(i % 50)).into_bytes())
            .collect()
    }

    #[test]
    fn paged_text_reads_lines_across_chunks() {
        let data = big_text(60_000); // ± 3 MB, lebih dari satu chunk
        assert!(data.len() as u64 > 2 * CHUNK);
        let mut v = Viewer::paged(
            "big".into(),
            data.len() as u64,
            false,
            Fs::Local,
            "/x".into(),
        );
        v.visible(10, 200);
        serve(&mut v, &data);
        assert_eq!(v.line_count(), 60_000);
        assert_eq!(v.indexing(), None);
        assert_eq!(texts(&v.visible(2, 200))[0], "line 000000 ");
        // Lompat ke tengah: baris yang melintasi batas chunk tetap utuh.
        for top in [255, 256, 257, 41_123, 59_998] {
            v.top = top;
            v.pump();
            serve(&mut v, &data);
            let rows = v.visible(2, 200);
            assert!(!rows[0].loading);
            assert_eq!(
                rows[0].text,
                format!("line {top:06} {}", "x".repeat(top % 50))
            );
            assert_eq!(rows[0].line, top);
        }
        // Akhir file.
        press(&mut v, KeyCode::Char('G'));
        serve(&mut v, &data);
        let rows = v.visible(2, 200);
        assert_eq!(rows.last().unwrap().line, 59_999);
    }

    #[test]
    fn paged_shows_loading_until_chunk_arrives() {
        let data = big_text(30_000);
        let mut v = Viewer::paged(
            "big".into(),
            data.len() as u64,
            false,
            Fs::Local,
            "/x".into(),
        );
        let rows = v.visible(5, 80);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].loading);
        let reqs = v.take_requests();
        assert!(reqs.iter().any(|r| matches!(r, ViewReq::Index)));
        assert!(reqs.iter().any(|r| matches!(r, ViewReq::Chunk(0))));
        // Permintaan yang sama tidak diulang selama masih berjalan.
        v.pump();
        assert!(v.take_requests().is_empty());
        v.on_chunk(0, Err("boom".into()));
        assert_eq!(v.read_error(), Some("boom"));
    }

    #[test]
    fn paged_search_crosses_chunk_boundaries() {
        let mut data = big_text(40_000);
        // Sisipkan kata di baris 30000, tepat melintasi batas potongan scan.
        let needle_line = 30_000;
        let pos = data
            .split(|&b| b == b'\n')
            .take(needle_line)
            .map(|l| l.len() + 1)
            .sum::<usize>();
        data.splice(pos..pos, b"NeEdLe ".iter().copied());
        let mut v = Viewer::paged(
            "big".into(),
            data.len() as u64,
            false,
            Fs::Local,
            "/x".into(),
        );
        v.visible(10, 80);
        serve(&mut v, &data);
        v.query = "needle".into();
        v.find(true);
        assert!(v.searching);
        serve(&mut v, &data);
        assert!(!v.searching);
        assert_eq!(v.hit, Some(needle_line));
        v.query = "tidak-ada".into();
        v.hit = None;
        v.find(true);
        serve(&mut v, &data);
        assert!(v.note.as_deref().unwrap().starts_with("No match"));
    }

    #[test]
    fn scanner_directions_and_hex() {
        let mut s = Scanner::new("ab", false, Some(1));
        for part in [b"ab\nx\na".as_slice(), b"b\nab\n"] {
            s.feed(part);
        }
        // Baris 0, 2, 3 cocok.
        assert_eq!(s.result(true), Some(2));
        assert_eq!(s.result(false), Some(0));
        let mut h = Scanner::new("ELF", true, None);
        let mut data = [0u8; 40];
        data[33..36].copy_from_slice(b"ELF");
        h.feed(&data[..34]);
        h.feed(&data[34..]);
        assert_eq!(h.result(true), Some(2));
        assert_eq!(pick_hit(&[1, 5, 9], Some(5), true), Some(9));
        assert_eq!(pick_hit(&[1, 5, 9], Some(1), false), Some(9));
    }

    #[test]
    fn index_chunk_checkpoints() {
        let data: Vec<u8> = (0..600).flat_map(|_| b"ab\n".to_vec()).collect();
        let step = index_chunk(&data, 0, 1, data.len() as u64);
        assert_eq!(step.lines, 600);
        assert_eq!(step.checkpoints, [256 * 3, 512 * 3]);
    }
}
