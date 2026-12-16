//! Palet warna tunggal shelm. Hanya warna 16/256 supaya aman di terminal
//! tanpa true color; warna dasar mengikuti tema terminal pengguna.

use ratatui::style::{Color, Modifier, Style};

/// Warna aksen utama (judul, seleksi, tombol).
pub const ACCENT: Color = Color::Cyan;
/// Latar kartu terpilih.
pub const SURFACE_SEL: Color = Color::Indexed(236);
pub const MUTED: Color = Color::DarkGray;
pub const OK: Color = Color::Green;
pub const WARN: Color = Color::Yellow;
pub const DANGER: Color = Color::Red;
pub const TAG: Color = Color::Magenta;

pub const DIM: Style = Style::new().fg(MUTED);

/// Warna batang pemakaian: hijau < 70%, kuning sampai 90%, merah di atasnya.
pub fn level(pct: u64) -> Color {
    match pct {
        p if p > 90 => DANGER,
        p if p >= 70 => WARN,
        _ => OK,
    }
}

/// Judul seksi / panel.
pub fn title() -> Style {
    Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
}

/// Chip filter.
pub fn chip(active: bool) -> Style {
    if active {
        Style::new()
            .fg(Color::Black)
            .bg(ACCENT)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::Gray)
    }
}

/// Border kartu host.
pub fn card_border(selected: bool) -> Style {
    if selected {
        Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::Indexed(240))
    }
}
