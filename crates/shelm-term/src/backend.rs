use std::time::Instant;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

/// Mode mouse yang diminta aplikasi remote (DECSET 1000/1002/1003).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MouseMode {
    #[default]
    Off,
    /// 1000: tekan & lepas tombol.
    Click,
    /// 1002: + gerakan saat tombol ditekan.
    Drag,
    /// 1003: + semua gerakan.
    Motion,
}

/// Encoding laporan mouse.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MouseEnc {
    #[default]
    X10,
    Utf8,
    Sgr,
}

/// Snapshot mode terminal yang memengaruhi encoding input. Tidak bergantung
/// pada backend tertentu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputMode {
    pub app_cursor: bool,
    pub app_keypad: bool,
    pub bracketed_paste: bool,
    pub focus_events: bool,
    pub alt_screen: bool,
    pub alternate_scroll: bool,
    /// LNM: Enter mengirim CR LF.
    pub lnm: bool,
    pub mouse: MouseMode,
    pub mouse_enc: MouseEnc,
}

/// Posisi kursor relatif terhadap area render. `None` = tersembunyi atau
/// berada di luar viewport (sedang scroll ke history).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CursorInfo {
    pub pos: Option<(u16, u16)>,
}

/// Event dari emulator yang perlu diketahui UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TermEvent {
    Title(String),
    ResetTitle,
    Bell,
    /// Aplikasi remote meminta menyalin teks ke clipboard (OSC 52).
    Clipboard(String),
    /// Shell melaporkan direktori kerja (OSC 7 `file://host/path`).
    Cwd(String),
}

/// Posisi absolut di grid: baris (`0` = baris teratas layar, negatif =
/// history) dan kolom.
pub type GridPos = (i32, u16);

/// Kontrak emulator terminal. Semua method mengunci state internal sendiri,
/// sehingga aman dipanggil dari session task dan UI task bersamaan.
pub trait TerminalBackend: Send + Sync + 'static {
    /// Umpankan output dari remote.
    fn process(&self, bytes: &[u8]);
    fn resize(&self, cols: u16, rows: u16);
    /// Gambar viewport ke `buf` di dalam `area`.
    fn render(&self, area: Rect, buf: &mut Buffer) -> CursorInfo;
    fn input_mode(&self) -> InputMode;
    /// Geser viewport scrollback. Positif = ke atas (history). `0` = kembali ke bawah.
    fn scroll(&self, delta: i32);
    /// Jumlah baris viewport sedang digeser ke history (0 = paling bawah).
    fn display_offset(&self) -> usize;
    /// Batas waktu synchronized update (DECSET 2026) yang sedang berjalan.
    fn sync_deadline(&self) -> Option<Instant>;
    /// Akhiri synchronized update yang melewati batas waktu.
    fn flush_sync(&self);
    /// (kolom, baris) layar.
    fn size(&self) -> (u16, u16);
    /// Jumlah baris history di atas layar.
    fn history_len(&self) -> usize;
    /// Posisi kursor terminal.
    fn cursor(&self) -> GridPos;
    /// Teks dari `a` sampai `b` (inklusif, urutan bebas). Baris yang
    /// ter-wrap otomatis disambung tanpa newline; spasi di ujung baris dibuang.
    fn text(&self, a: GridPos, b: GridPos) -> String;
    /// Isi layar utama + history (maks `max_lines` baris terakhir) sebagai
    /// teks ber-SGR, untuk diputar ulang ke emulator baru. `None` saat
    /// aplikasi layar penuh (alt screen) aktif.
    fn dump_ansi(&self, max_lines: usize) -> Option<Vec<u8>>;
}
