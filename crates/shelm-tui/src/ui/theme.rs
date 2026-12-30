//! Warna shelm per **peran** (M49). Semua warna antarmuka diambil lewat
//! fungsi di sini (`accent()`, `warn()`, `selection()`, …), tidak ditulis
//! langsung di kode tampilan, sehingga preset theme (M50) cukup mengganti
//! satu [`Theme`]. Bawaan hanya memakai warna 16/256 supaya aman di terminal
//! tanpa true color; warna dasar teks mengikuti tema terminal pengguna.
//!
//! Pengecualian yang sengaja tidak lewat peran: warna aksen per host
//! ([`host_accent`], data milik user) dan palet emulator terminal
//! (`shelm-term`, isi sesi).

use std::sync::RwLock;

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
    /// Latar target klik di bawah kursor mouse (M56).
    pub hover: Color,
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
    hover: Color::Indexed(238),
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

/// Untuk terminal berlatar terang (M50): teks redup dan latar pilihan
/// abu-abu muda, kuning diganti oranye gelap agar terbaca di atas putih,
/// status bar terang.
pub const LIGHT: Theme = Theme {
    accent: Color::Blue,
    on_accent: Color::White,
    muted: Color::Indexed(244),
    subtle: Color::Indexed(240),
    selection: Color::Indexed(252),
    selection_dim: Color::Indexed(254),
    surface_sel: Color::Indexed(254),
    hover: Color::Indexed(255),
    line: Color::Indexed(250),
    border: Color::Indexed(248),
    ok: Color::Indexed(28),
    warn: Color::Indexed(130),
    on_warn: Color::White,
    danger: Color::Indexed(160),
    on_danger: Color::White,
    tag: Color::Indexed(127),
    on_tag: Color::White,
    info: Color::Indexed(25),
    dir: Color::Blue,
    link: Color::Indexed(30),
    inverse_bg: Color::Black,
    inverse_fg: Color::White,
    bar_bg: Color::Indexed(253),
};

/// Kontras tinggi untuk latar gelap (M50): warna terang, teks redup lebih
/// terang, pilihan berlatar biru tua.
pub const HIGH_CONTRAST: Theme = Theme {
    accent: Color::LightCyan,
    on_accent: Color::Black,
    muted: Color::Gray,
    subtle: Color::White,
    selection: Color::Indexed(24),
    selection_dim: Color::Indexed(236),
    surface_sel: Color::Indexed(237),
    hover: Color::Indexed(239),
    line: Color::Indexed(245),
    border: Color::Indexed(250),
    ok: Color::LightGreen,
    warn: Color::LightYellow,
    on_warn: Color::Black,
    danger: Color::LightRed,
    on_danger: Color::Black,
    tag: Color::LightMagenta,
    on_tag: Color::Black,
    info: Color::LightCyan,
    dir: Color::LightBlue,
    link: Color::LightCyan,
    inverse_bg: Color::White,
    inverse_fg: Color::Black,
    bar_bg: Color::Black,
};

/// Nama preset untuk `theme = "…"` di `settings.toml`, urut tampil.
pub const PRESETS: [(&str, Theme); 3] = [
    ("default", DEFAULT),
    ("light", LIGHT),
    ("high-contrast", HIGH_CONTRAST),
];

/// Preset menurut nama (tanpa beda huruf besar; `_` dan spasi = `-`).
pub fn preset(name: &str) -> Option<Theme> {
    let n = name.trim().to_ascii_lowercase().replace(['_', ' '], "-");
    PRESETS.iter().find(|(p, _)| *p == n).map(|(_, t)| *t)
}

/// Theme dari setelan: preset lalu aksen global. Peringatan untuk nilai
/// yang tidak dikenal (theme bawaan / aksen preset tetap dipakai).
pub fn from_settings(theme: Option<&str>, accent: Option<&str>) -> (Theme, Vec<String>) {
    let mut warn = Vec::new();
    let mut t = match theme {
        None => DEFAULT,
        Some(n) => preset(n).unwrap_or_else(|| {
            let names: Vec<&str> = PRESETS.iter().map(|(p, _)| *p).collect();
            // `default, light or high-contrast`
            let (last, rest) = names.split_last().expect("ada preset");
            warn.push(format!(
                "settings.toml: unknown theme \"{}\" (use {} or {last}); using default",
                n.trim(),
                rest.join(", ")
            ));
            DEFAULT
        }),
    };
    if let Some(a) = accent.filter(|a| !a.trim().is_empty()) {
        match shelm_core::HostColor::parse(a) {
            Ok(c) => {
                t.accent = host_accent(c);
                t.on_accent = text_on(t.accent);
            }
            Err(_) => warn.push(format!(
                "settings.toml: invalid accent \"{}\" (use red, blue… or #rrggbb); using theme accent",
                a.trim()
            )),
        }
    }
    (t, warn)
}

/// Warna teks yang terbaca di atas latar `bg`: hitam untuk warna terang,
/// putih untuk warna gelap.
pub fn text_on(bg: Color) -> Color {
    let dark = match bg {
        Color::Rgb(r, g, b) => {
            // Luminans relatif sederhana (sRGB tanpa linearisasi).
            (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)) < 140.0
        }
        Color::Black
        | Color::Red
        | Color::Blue
        | Color::Magenta
        | Color::DarkGray
        | Color::Green => true,
        _ => false,
    };
    if dark { Color::White } else { Color::Black }
}

static CURRENT: RwLock<Theme> = RwLock::new(DEFAULT);

/// Pasang theme (saat start, atau saat user memilih preset di palette).
pub fn set(t: Theme) {
    if let Ok(mut c) = CURRENT.write() {
        *c = t;
    }
}

/// Theme aktif.
pub fn current() -> Theme {
    CURRENT.read().map(|t| *t).unwrap_or(DEFAULT)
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
    hover,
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
        let t = DEFAULT;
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

    #[test]
    fn presets_and_accent_from_settings() {
        assert_eq!(from_settings(None, None), (DEFAULT, vec![]));
        assert_eq!(from_settings(Some("Light"), None).0, LIGHT);
        assert_eq!(from_settings(Some("high_contrast"), None).0, HIGH_CONTRAST);
        let (t, w) = from_settings(Some("neon"), None);
        assert_eq!(t, DEFAULT);
        assert_eq!(
            w,
            [
                "settings.toml: unknown theme \"neon\" (use default, light or high-contrast); using default"
            ]
        );
        // Aksen global menggantikan aksen preset; teks di atasnya ikut kontras.
        let (t, w) = from_settings(Some("light"), Some("magenta"));
        assert!(w.is_empty());
        assert_eq!((t.accent, t.on_accent), (Color::Magenta, Color::White));
        assert_eq!(t.warn, LIGHT.warn, "peran lain tetap dari preset");
        let (t, _) = from_settings(None, Some("#ffd700"));
        assert_eq!(
            (t.accent, t.on_accent),
            (Color::Rgb(255, 215, 0), Color::Black)
        );
        let (t, w) = from_settings(None, Some("ungu"));
        assert_eq!(t.accent, DEFAULT.accent);
        assert_eq!(w.len(), 1);
        assert_eq!(
            w,
            [
                "settings.toml: invalid accent \"ungu\" (use red, blue… or #rrggbb); using theme accent"
            ]
        );
    }
}
