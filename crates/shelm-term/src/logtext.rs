//! Pembersih output terminal untuk session log: escape sequence dibuang,
//! hasilnya teks biasa per baris. Bekerja secara streaming, jadi sequence
//! dan karakter UTF-8 yang terpotong di antara dua chunk tetap benar.
//!
//! Aturan:
//! - CSI, OSC, DCS, APC, PM, SOS, dan escape pendek dibuang.
//! - `\r\n` / `\n` mengakhiri baris. CR tunggal lalu teks = baris ditulis
//!   ulang dari awal (progress bar), jadi hanya keadaan akhirnya yang masuk.
//! - Backspace menghapus satu karakter; karakter kontrol lain dibuang.
//! - Selama layar alternatif aktif (vim, htop, less), isi tidak direkam.
//!   Sebagai gantinya ditulis satu baris penanda.

/// Penanda di log saat aplikasi layar penuh dibuka.
pub const FULLSCREEN_MARK: &str = "── full-screen app ──";
/// Penanda sebelum layar terakhir aplikasi layar penuh (M38).
pub const LAST_SCREEN_MARK: &str = "── last screen ──";
/// Penanda setelah layar terakhir.
pub const LAST_SCREEN_END: &str = "── end of last screen ──";

/// Baris yang tidak kunjung diakhiri newline dipotong di panjang ini.
const MAX_LINE: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Ground,
    Esc,
    /// Escape dengan byte intermediate, mis. `ESC ( B`.
    EscInter,
    Csi,
    /// String OSC/DCS/APC/PM/SOS, berakhir di BEL atau ST.
    Str,
    StrEsc,
}

#[derive(Debug, Default)]
pub struct TextLog {
    state: State,
    line: Vec<u8>,
    /// CR yang belum jelas artinya: diikuti `\n` (baris baru) atau teks
    /// (tulis ulang baris).
    pending_cr: bool,
    /// Parameter CSI yang sedang dibaca.
    csi: Vec<u8>,
    alt: bool,
}

impl TextLog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Layar alternatif sedang aktif.
    pub fn in_alt_screen(&self) -> bool {
        self.alt
    }

    /// Umpankan output remote; kembalikan baris yang sudah lengkap
    /// (masing-masing diakhiri `\n`).
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for &b in bytes {
            self.byte(b, &mut out);
        }
        out
    }

    /// Seperti [`feed`](Self::feed), tetapi berhenti tepat sebelum byte
    /// terakhir sequence yang keluar dari layar alternatif. Mengembalikan
    /// indeks byte itu (belum diproses), agar pemanggil bisa mengambil isi
    /// layar aplikasi sebelum emulator kembali ke layar utama.
    pub fn feed_split(&mut self, bytes: &[u8]) -> (Vec<u8>, Option<usize>) {
        let mut out = Vec::new();
        for (i, &b) in bytes.iter().enumerate() {
            if self.alt && self.state == State::Csi && b == b'l' && self.is_alt_mode() {
                return (out, Some(i));
            }
            self.byte(b, &mut out);
        }
        (out, None)
    }

    /// Parameter CSI yang sedang dibaca berisi mode layar alternatif.
    fn is_alt_mode(&self) -> bool {
        self.csi.first() == Some(&b'?')
            && self.csi[1..]
                .split(|&c| c == b';')
                .any(|p| matches!(p, b"1049" | b"1047" | b"47"))
    }

    /// Sisa baris yang belum diakhiri newline (dipanggil saat log ditutup).
    pub fn finish(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        if !self.line.is_empty() && !self.alt {
            self.emit(&mut out);
        }
        self.line.clear();
        self.pending_cr = false;
        out
    }

    fn emit(&mut self, out: &mut Vec<u8>) {
        // Spasi di ujung baris (sisa penghapusan layar) tidak berguna.
        let end = self
            .line
            .iter()
            .rposition(|&c| c != b' ' && c != b'\t')
            .map_or(0, |i| i + 1);
        out.extend_from_slice(&self.line[..end]);
        out.push(b'\n');
        self.line.clear();
    }

    fn byte(&mut self, b: u8, out: &mut Vec<u8>) {
        match self.state {
            State::Ground => self.ground(b, out),
            State::Esc => {
                self.state = match b {
                    b'[' => {
                        self.csi.clear();
                        State::Csi
                    }
                    b']' | b'P' | b'_' | b'^' | b'X' => State::Str,
                    0x20..=0x2f => State::EscInter,
                    // ESC ESC: mulai ulang.
                    0x1b => State::Esc,
                    _ => State::Ground,
                };
            }
            State::EscInter => {
                if !(0x20..=0x2f).contains(&b) {
                    self.state = State::Ground;
                }
            }
            State::Csi => match b {
                0x40..=0x7e => {
                    self.state = State::Ground;
                    self.csi_final(b, out);
                }
                // CAN / SUB membatalkan sequence.
                0x18 | 0x1a => self.state = State::Ground,
                0x1b => self.state = State::Esc,
                _ => {
                    if self.csi.len() < 64 {
                        self.csi.push(b);
                    }
                }
            },
            State::Str => match b {
                0x07 | 0x18 | 0x1a => self.state = State::Ground,
                0x1b => self.state = State::StrEsc,
                _ => {}
            },
            State::StrEsc => {
                self.state = if b == b'\\' {
                    State::Ground
                } else {
                    State::Str
                };
            }
        }
    }

    fn ground(&mut self, b: u8, out: &mut Vec<u8>) {
        match b {
            0x1b => self.state = State::Esc,
            b'\n' => {
                self.pending_cr = false;
                if !self.alt {
                    self.emit(out);
                }
            }
            b'\r' => self.pending_cr = true,
            0x08 => {
                self.take_cr();
                // Hapus satu karakter UTF-8 utuh (byte lanjutan 10xxxxxx dulu).
                while let Some(c) = self.line.pop() {
                    if c & 0xC0 != 0x80 {
                        break;
                    }
                }
            }
            b'\t' => self.push(b, out),
            0x00..=0x1f | 0x7f => {}
            _ => self.push(b, out),
        }
    }

    /// CR tunggal yang diikuti teks: baris ditulis ulang dari awal.
    fn take_cr(&mut self) {
        if self.pending_cr {
            self.pending_cr = false;
            self.line.clear();
        }
    }

    fn push(&mut self, b: u8, out: &mut Vec<u8>) {
        if self.alt {
            return;
        }
        self.take_cr();
        self.line.push(b);
        // Output tanpa newline (mis. data biner) jangan menumpuk di memori.
        if self.line.len() >= MAX_LINE {
            self.emit(out);
        }
    }

    fn csi_final(&mut self, fin: u8, out: &mut Vec<u8>) {
        if !(fin == b'h' || fin == b'l') || !self.is_alt_mode() {
            return;
        }
        let enter = fin == b'h';
        if enter && !self.alt {
            // Baris yang sedang berjalan (mis. prompt + perintah `vim`) ditutup
            // dulu, lalu penanda.
            if !self.line.is_empty() {
                self.pending_cr = false;
                self.emit(out);
            }
            out.extend_from_slice(FULLSCREEN_MARK.as_bytes());
            out.push(b'\n');
        }
        if !enter {
            self.line.clear();
            self.pending_cr = false;
        }
        self.alt = enter;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(chunks: &[&[u8]]) -> String {
        let mut t = TextLog::new();
        let mut out = Vec::new();
        for c in chunks {
            out.extend(t.feed(c));
        }
        out.extend(t.finish());
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn feed_split_stops_before_alt_exit() {
        let mut t = TextLog::new();
        let data = b"$ vim\r\n\x1b[?1049hEDIT\x1b[?1049l$ ";
        let (out, at) = t.feed_split(data);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("$ vim\n{FULLSCREEN_MARK}\n")
        );
        let i = at.unwrap();
        assert_eq!(data[i], b'l');
        assert!(t.in_alt_screen(), "belum keluar sebelum byte itu diproses");
        let _ = t.feed(&data[i..i + 1]);
        assert!(!t.in_alt_screen());
        let (out, at) = t.feed_split(&data[i + 1..]);
        assert_eq!(at, None);
        assert!(out.is_empty());
        assert_eq!(String::from_utf8(t.finish()).unwrap(), "$\n");
        // Di luar layar alternatif, `?1049l` tidak memecah.
        let mut t = TextLog::new();
        assert_eq!(t.feed_split(b"a\x1b[?1049lb").1, None);
        // Mode lain (mis. kursor `?25l`) tidak memecah.
        let mut t = TextLog::new();
        t.feed(b"\x1b[?1049h");
        assert_eq!(t.feed_split(b"\x1b[?25l").1, None);
    }

    #[test]
    fn colors_and_titles_removed() {
        assert_eq!(
            clean(&[b"\x1b[1;31mERR\x1b[0m ok\r\n\x1b]0;user@host: ~\x07$ ls\r\n"]),
            "ERR ok\n$ ls\n"
        );
        // ST sebagai penutup OSC, dan escape pendek / charset.
        assert_eq!(clean(&[b"\x1b]2;t\x1b\\a\x1b(Bb\x1b=c\n"]), "abc\n");
    }

    #[test]
    fn sequences_split_across_chunks() {
        assert_eq!(
            clean(&[
                b"he\x1b",
                b"[3",
                b"2mllo\x1b]0;ti",
                b"tle\x07 wor",
                b"ld\r",
                b"\n"
            ]),
            "hello world\n"
        );
    }

    #[test]
    fn utf8_split_across_chunks() {
        let s = "héllo ✓\n".as_bytes();
        let (a, b) = s.split_at(2); // memotong di tengah 'é'
        assert_eq!(clean(&[a, b]), "héllo ✓\n");
    }

    #[test]
    fn progress_bar_keeps_final_state() {
        assert_eq!(clean(&[b"10%\r50%\r", b"100%\r\ndone\n"]), "100%\ndone\n");
        // CR lalu escape (hapus baris) lalu teks: tetap ditulis ulang.
        assert_eq!(clean(&[b"downloading\r\x1b[Kfinished\n"]), "finished\n");
    }

    #[test]
    fn backspace_and_controls() {
        // Shell menghapus huruf dengan BS + hapus-ke-ujung-baris.
        assert_eq!(clean(&[b"lss\x08\x1b[K -la\x07\n"]), "ls -la\n");
        assert_eq!(clean(&[b"caf\xc3\xa9\x08e\n"]), "cafe\n");
        assert_eq!(clean(&[b"a\tb\x00\x7fc   \n"]), "a\tbc\n");
    }

    #[test]
    fn fullscreen_app_replaced_by_marker() {
        let log = clean(&[
            b"$ vim notes\r\n\x1b[?1049h\x1b[H\x1b[2Jline in vim\r\n~\r\n",
            b"\x1b[?1049l$ echo back\r\nback\r\n",
        ]);
        assert_eq!(
            log,
            format!("$ vim notes\n{FULLSCREEN_MARK}\n$ echo back\nback\n")
        );
        // Mode gabungan `?1;1049h` juga dikenali, dan baris berjalan ditutup dulu.
        let mut t = TextLog::new();
        let out = t.feed(b"$ htop\x1b[?1;1049h");
        assert!(t.in_alt_screen());
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("$ htop\n{FULLSCREEN_MARK}\n")
        );
    }

    #[test]
    fn partial_line_flushed_on_finish() {
        let mut t = TextLog::new();
        assert!(t.feed(b"$ ").is_empty());
        assert_eq!(t.finish(), b"$\n");
    }

    #[test]
    fn very_long_line_is_split() {
        let mut t = TextLog::new();
        let out = t.feed(&vec![b'x'; MAX_LINE + 10]);
        assert_eq!(out.len(), MAX_LINE + 1);
        assert_eq!(t.finish().len(), 11);
    }
}
