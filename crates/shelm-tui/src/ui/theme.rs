//! Warna shelm per **peran** (M49). Semua warna antarmuka diambil lewat
//! fungsi di sini (`accent()`, `warn()`, `selection()`, …), tidak ditulis
//! langsung di kode tampilan, sehingga preset theme (M50) cukup mengganti
//! satu [`Theme`]. Bawaan hanya memakai warna 16/256 supaya aman di terminal
//! tanpa true color; warna dasar teks mengikuti tema terminal pengguna.
//!
//! Pengecualian yang sengaja tidak lewat peran: warna aksen per host
//! ([`host_accent`], data milik user) dan palet emulator terminal
//! (`shelm-term`, isi sesi).

use std::sync::OnceLock;

use ratatui::style::{Color, Modifier, Style};

/// Satu set warna per peran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    /// Aksen utama: judul, item aktif, tombol, kursor pilihan.
    pub accent: Color,
    /// Teks di atas latar `accent`.
    pub on_accent: Color,
    /// Teks sekunder / redup.
    pub muted: Color,
    /// Teks pendukung yang sedikit lebih terang dari `muted` (bantuan, chip).
    pub subtle: Color,
    /// Latar baris terpilih di daftar.
    pub selection: Color,
    /// Latar baris terpilih di panel yang tidak aktif.
    pub selection_dim: Color,
    /// Latar kartu terpilih.
    pub surface_sel: Color,
    /// Garis pemisah tipis.
    pub line: Color,
    /// Border kartu yang tidak dipilih.
    pub border: Color,
    pub ok: Color,
    pub warn: Color,
    /// Teks di atas latar `warn` (sorotan, lencana).
    pub on_warn: Color,
    pub danger: Color,
    /// Teks di atas latar `danger` (lencana REC, konfirmasi berbahaya).
    pub on_danger: Color,
    /// Tag, jump host / proxy, daftar host di workspace.
    pub tag: Color,
    /// Teks di atas latar `tag`.
    pub on_tag: Color,
    /// Status informatif yang bukan ok/peringatan (verifikasi berjalan, sesi
    /// masih terbuka).
    pub info: Color,
    /// Direktori dan symlink di SFTP.
    pub dir: Color,
    pub link: Color,
    /// Lencana terbalik (mis. tab aktif saat zoom) dan teksnya.
    pub inverse_bg: Color,
    pub inverse_fg: Color,
    /// Latar status bar.
    pub bar_bg: Color,
}

/// Warna bawaan: sama persis dengan tampilan sebelum M49.
pub const DEFAULT: Theme = Theme {
    accent: Color::Cyan,
    on_accent: Color::Black,
    muted: Color::DarkGray,
    subtle: Color::Gray,
    selection: Color::DarkGray,
    selection_dim: Color::Rgb(40, 40, 40),
    surface_sel: Color::Indexed(236),
    line: Color::Indexed(238),
    border: Color::Indexed(240),
    ok: Color::Green,
    warn: Color::Yellow,
    on_warn: Color::Black,
    danger: Color::Red,
    on_danger: Color::White,
    tag: Color::Magenta,
    on_tag: Color::Black,
    info: Color::Cyan,
    dir: Color::Blue,
    link: Color::Cyan,
    inverse_bg: Color::White,
    inverse_fg: Color::Black,
    bar_bg: Color::Black,
};

static CURRENT: OnceLock<Theme> = OnceLock::new();

/// Pasang theme sekali saat start (sebelum layar pertama digambar).
#[allow(dead_code)]
pub fn set(t: Theme) {
    let _ = CURRENT.set(t);
}

/// Theme aktif.
pub fn current() -> &'static Theme {
    CURRENT.get_or_init(|| DEFAULT)
}

macro_rules! roles {
    ($($name:ident),* $(,)?) => {
        $(
            #[inline]
            pub fn $name() -> Color {
                current().$name
            }
        )*
    };
}

roles!(
    accent,
    on_accent,
    muted,
    subtle,
    selection,
    selection_dim,
    surface_sel,
    line,
    border,
    ok,
    warn,
    on_warn,
    danger,
    on_danger,
    tag,
    on_tag,
    info,
    dir,
    link,
    inverse_bg,
    inverse_fg,
    bar_bg,
);

/// Teks redup.
pub fn dim() -> Style {
    Style::new().fg(muted())
}

/// Warna batang pemakaian: hijau < 70%, kuning sampai 90%, merah di atasnya.
pub fn level(pct: u64) -> Color {
    match pct {
        p if p > 90 => danger(),
        p if p >= 70 => warn(),
        _ => ok(),
    }
}

/// Judul seksi / panel.
pub fn title() -> Style {
    Style::new().fg(accent()).add_modifier(Modifier::BOLD)
}

/// Chip filter.
pub fn chip(active: bool) -> Style {
    if active {
        Style::new()
            .fg(on_accent())
            .bg(accent())
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(subtle())
    }
}

/// Border kartu host; `accent` = warna host (M25).
pub fn card_border(selected: bool, host: Option<Color>) -> Style {
    match (selected, host) {
        (true, a) => Style::new()
            .fg(a.unwrap_or(accent()))
            .add_modifier(Modifier::BOLD),
        (false, Some(a)) => Style::new().fg(a),
        (false, None) => Style::new().fg(border()),
    }
}

/// Warna ratatui untuk warna aksen host (data user, bukan peran theme).
pub fn host_accent(c: shelm_core::HostColor) -> Color {
    use shelm_core::{HostColor, NamedColor as N};
    match c {
        HostColor::Rgb(r, g, b) => Color::Rgb(r, g, b),
        HostColor::Named(n) => match n {
            N::Red => Color::Red,
            N::Green => Color::Green,
            N::Yellow => Color::Yellow,
            N::Blue => Color::Blue,
            N::Magenta => Color::Magenta,
            N::Cyan => Color::Cyan,
            N::White => Color::White,
            N::Gray => Color::Gray,
            N::LightRed => Color::LightRed,
            N::LightGreen => Color::LightGreen,
            N::LightYellow => Color::LightYellow,
            N::LightBlue => Color::LightBlue,
            N::LightMagenta => Color::LightMagenta,
            N::LightCyan => Color::LightCyan,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_matches_pre_m49_palette() {
        // Nilai yang dulu ditulis langsung di kode tampilan.
        let t = current();
        assert_eq!(*t, DEFAULT);
        assert_eq!(
            (t.accent, t.muted, t.ok, t.warn, t.danger, t.tag),
            (
                Color::Cyan,
                Color::DarkGray,
                Color::Green,
                Color::Yellow,
                Color::Red,
                Color::Magenta
            )
        );
        assert_eq!(t.surface_sel, Color::Indexed(236));
        assert_eq!(level(95), Color::Red);
        assert_eq!(dim(), Style::new().fg(Color::DarkGray));
    }
}
