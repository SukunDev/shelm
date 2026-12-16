//! Geometri dan navigasi grid kartu host. Fungsi murni: diuji tanpa UI.
//!
//! Konten grid tersusun per seksi (grup): satu baris judul, lalu baris-baris
//! kartu setinggi [`CARD_H`]. Antar-seksi ada satu baris kosong.

use ratatui::layout::Rect;

pub const CARD_MIN_W: u16 = 30;
pub const CARD_H: u16 = 5;
pub const GAP: u16 = 1;

/// Jumlah kolom dan lebar kartu untuk lebar area `width`.
pub fn grid_cols(width: u16) -> (usize, u16) {
    if width < CARD_MIN_W {
        return (1, width.max(1));
    }
    let cols = ((width + GAP) / (CARD_MIN_W + GAP)).max(1);
    let card_w = (width + GAP) / cols - GAP;
    (cols as usize, card_w)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Left,
    Right,
    Up,
    Down,
}

/// (indeks seksi, posisi di seksi) untuk indeks global `sel`.
fn locate(lens: &[usize], sel: usize) -> Option<(usize, usize)> {
    let mut start = 0;
    for (si, &len) in lens.iter().enumerate() {
        if sel < start + len {
            return Some((si, sel - start));
        }
        start += len;
    }
    None
}

fn section_start(lens: &[usize], si: usize) -> usize {
    lens[..si].iter().sum()
}

/// Pilihan baru setelah navigasi `dir`. Kiri/kanan linear (menembus seksi);
/// atas/bawah ke baris tetangga di kolom yang sama, menyeberang seksi.
pub fn navigate(lens: &[usize], cols: usize, sel: usize, dir: Nav) -> usize {
    let total: usize = lens.iter().sum();
    if total == 0 {
        return 0;
    }
    let sel = sel.min(total - 1);
    let cols = cols.max(1);
    let Some((si, pos)) = locate(lens, sel) else {
        return sel;
    };
    let (row, col) = (pos / cols, pos % cols);
    let len = lens[si];
    match dir {
        Nav::Left => sel.saturating_sub(1),
        Nav::Right => (sel + 1).min(total - 1),
        Nav::Down => {
            if (row + 1) * cols < len {
                section_start(lens, si) + ((row + 1) * cols + col).min(len - 1)
            } else if let Some(next) = (si + 1..lens.len()).find(|&n| lens[n] > 0) {
                section_start(lens, next) + col.min(lens[next] - 1)
            } else {
                sel
            }
        }
        Nav::Up => {
            if row > 0 {
                sel - cols
            } else if let Some(prev) = (0..si).rev().find(|&p| lens[p] > 0) {
                let plen = lens[prev];
                let last_row = (plen - 1) / cols;
                section_start(lens, prev) + (last_row * cols + col).min(plen - 1)
            } else {
                sel
            }
        }
    }
}

/// Baris konten (relatif ke atas grid) tempat kartu `sel` dimulai, dan tinggi
/// total konten.
pub fn card_line(lens: &[usize], cols: usize, sel: usize) -> u16 {
    let cols = cols.max(1);
    let mut y = 0u16;
    let mut start = 0;
    for &len in lens {
        if len == 0 {
            continue;
        }
        if sel < start + len {
            let row = (sel - start) / cols;
            return y + 1 + row as u16 * CARD_H;
        }
        y += section_height(len, cols) + 1;
        start += len;
    }
    0
}

pub fn section_height(len: usize, cols: usize) -> u16 {
    1 + len.div_ceil(cols.max(1)) as u16 * CARD_H
}

pub fn content_height(lens: &[usize], cols: usize) -> u16 {
    let parts: Vec<u16> = lens
        .iter()
        .filter(|&&l| l > 0)
        .map(|&l| section_height(l, cols))
        .collect();
    parts.iter().sum::<u16>() + parts.len().saturating_sub(1) as u16
}

/// Offset scroll agar kartu di baris `top` (setinggi `CARD_H`) terlihat.
/// Kartu pertama seksi ikut menampilkan judulnya.
pub fn scroll_for(top: u16, viewport: u16, current: u16) -> u16 {
    let want_top = top.saturating_sub(1);
    if want_top < current {
        want_top
    } else if top + CARD_H > current + viewport {
        (top + CARD_H).saturating_sub(viewport)
    } else {
        current
    }
}

/// Geometri hasil gambar terakhir, untuk navigasi dan klik mouse.
#[derive(Debug, Default, Clone)]
pub struct HostGridGeom {
    pub cols: usize,
    pub scroll: u16,
    /// Tinggi area grid (baris).
    pub viewport: u16,
    /// (indeks `visible`, area kartu di layar).
    pub cards: Vec<(usize, Rect)>,
    /// (indeks chip, area di layar).
    pub chips: Vec<(usize, Rect)>,
}

impl HostGridGeom {
    pub fn card_at(&self, x: u16, y: u16) -> Option<usize> {
        self.cards
            .iter()
            .find(|(_, r)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
            .map(|(i, _)| *i)
    }

    pub fn chip_at(&self, x: u16, y: u16) -> Option<usize> {
        self.chips
            .iter()
            .find(|(_, r)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
            .map(|(i, _)| *i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_fit_width() {
        assert_eq!(grid_cols(20), (1, 20));
        assert_eq!(grid_cols(30), (1, 30));
        assert_eq!(grid_cols(61), (2, 30));
        assert_eq!(grid_cols(100), (3, 32));
        assert_eq!(grid_cols(136), (4, 33));
    }

    #[test]
    fn navigation_in_grid_and_across_sections() {
        // Seksi A: 5 kartu (2 baris di 3 kolom), seksi B: 2 kartu.
        let lens = [5, 2];
        let n = |sel, d| navigate(&lens, 3, sel, d);
        assert_eq!(n(0, Nav::Right), 1);
        assert_eq!(n(2, Nav::Right), 3); // linear
        assert_eq!(n(6, Nav::Right), 6); // ujung
        assert_eq!(n(0, Nav::Left), 0);
        assert_eq!(n(1, Nav::Down), 4); // baris 2 kolom 1
        assert_eq!(n(2, Nav::Down), 4); // baris 2 lebih pendek: clamp
        assert_eq!(n(4, Nav::Down), 6); // ke seksi B, kolom 1
        assert_eq!(n(3, Nav::Down), 5); // seksi B kolom 0
        assert_eq!(n(6, Nav::Down), 6);
        assert_eq!(n(6, Nav::Up), 4); // ke baris terakhir seksi A, kolom 1
        assert_eq!(n(5, Nav::Up), 3);
        assert_eq!(n(4, Nav::Up), 1);
        assert_eq!(n(1, Nav::Up), 1);
        assert_eq!(navigate(&[], 3, 0, Nav::Down), 0);
    }

    #[test]
    fn lines_and_scroll() {
        let lens = [5, 2];
        // Seksi A: judul (1) + 2 baris kartu (10) = 11; lalu 1 kosong.
        assert_eq!(card_line(&lens, 3, 0), 1);
        assert_eq!(card_line(&lens, 3, 4), 6);
        assert_eq!(card_line(&lens, 3, 5), 13);
        assert_eq!(content_height(&lens, 3), 11 + 1 + 6);
        // Viewport 10 baris.
        assert_eq!(scroll_for(1, 10, 0), 0);
        assert_eq!(scroll_for(13, 10, 0), 8);
        assert_eq!(scroll_for(1, 10, 8), 0);
        assert_eq!(scroll_for(6, 10, 3), 3);
    }
}
