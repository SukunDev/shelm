//! Session log: output terminal satu pane direkam sebagai teks bersih
//! (tanpa escape sequence) ke `~/.local/state/shelm/logs/<host>/`.
//!
//! Slot log dimiliki pane, bukan sesi, sehingga rekaman berlanjut ke file
//! yang sama saat koneksi disambung ulang.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use shelm_core::HostTarget;
use shelm_term::TerminalBackend;
use shelm_term::logtext::{LAST_SCREEN_END, LAST_SCREEN_MARK, TextLog};
use tracing::warn;

use crate::layout::PaneId;
use crate::private_fs::{create_unique, file_stamp, safe_name, stamp};
use crate::specs_ui::now_secs;
use crate::tabs::{PaneKind, PaneState};
use crate::ui::short_path;

/// Slot log milik pane; `None` = tidak merekam.
pub type LogSlot = Arc<Mutex<Option<SessionLog>>>;

pub struct SessionLog {
    file: BufWriter<File>,
    text: TextLog,
    path: PathBuf,
    /// Ada data yang belum di-flush ke disk.
    dirty: bool,
    /// Tulis layar terakhir aplikasi layar penuh saat ditutup (M38).
    last_screen: bool,
    /// Isi layar aplikasi layar penuh setelah chunk sebelumnya: layar yang
    /// terakhir dilihat user sebelum aplikasi ditutup.
    alt_snapshot: Option<String>,
}

impl SessionLog {
    /// Buat file log baru: `<logs>/<host>/<YYYY-MM-DD_HH-MM-SS>Z-p<pane>.log`.
    pub fn create(
        logs_dir: &Path,
        host_id: &str,
        host_name: &str,
        target: &HostTarget,
        pane: PaneId,
        continued_from: Option<&str>,
    ) -> std::io::Result<Self> {
        let dir = logs_dir.join(safe_name(host_id));
        let now = now_secs();
        // Dua log untuk pane yang sama di detik yang sama mendapat akhiran.
        let (file, path) = create_unique(&dir, &format!("{}-p{pane}", file_stamp(now)), "log")?;
        let mut log = Self {
            file: BufWriter::new(file),
            text: TextLog::new(),
            path,
            dirty: false,
            last_screen: true,
            alt_snapshot: None,
        };
        // Log lanjutan setelah shelm dibuka lagi (M45) menyebut file lamanya;
        // file lama tidak pernah ditimpa atau ditambahi.
        let cont = match continued_from {
            Some(p) if !p.is_empty() => format!("# continued from: {p}\n"),
            Some(_) => "# continued from an earlier session\n".to_string(),
            None => String::new(),
        };
        let header = format!(
            "# shelm session log\n# host: {host_name} ({}@{}:{})\n# started: {} UTC\n{cont}\n",
            target.user,
            target.host,
            target.port,
            stamp(now)
        );
        log.file.write_all(header.as_bytes())?;
        log.file.flush()?;
        Ok(log)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Rekam output remote (bersihkan escape sequence lebih dulu).
    pub fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let out = self.text.feed(bytes);
        if !out.is_empty() {
            self.file.write_all(&out)?;
            self.dirty = true;
        }
        Ok(())
    }

    /// Atur rekaman layar terakhir aplikasi layar penuh.
    pub fn with_last_screen(mut self, on: bool) -> Self {
        self.last_screen = on;
        self
    }

    /// Tulis isi layar aplikasi layar penuh di antara penanda; baris
    /// kosong di akhir dan spasi di ujung baris dibuang.
    fn screen(&mut self, screen: &str) -> std::io::Result<()> {
        let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
        let end = lines
            .iter()
            .rposition(|l| !l.is_empty())
            .map_or(0, |i| i + 1);
        let mut out = format!("{LAST_SCREEN_MARK}\n");
        for l in &lines[..end] {
            out.push_str(l);
            out.push('\n');
        }
        out.push_str(LAST_SCREEN_END);
        out.push('\n');
        self.file.write_all(out.as_bytes())?;
        self.dirty = true;
        Ok(())
    }

    /// Tandai sambung ulang di log.
    pub fn note(&mut self, msg: &str) -> std::io::Result<()> {
        let mut out = self.text.finish();
        out.extend_from_slice(format!("# {msg}: {} UTC\n", stamp(now_secs())).as_bytes());
        self.file.write_all(&out)?;
        self.dirty = true;
        Ok(())
    }

    pub fn flush(&mut self) -> std::io::Result<()> {
        if self.dirty {
            self.file.flush()?;
            self.dirty = false;
        }
        Ok(())
    }
}

impl Drop for SessionLog {
    /// Tutup log: sisa baris + penanda akhir.
    fn drop(&mut self) {
        let mut out = self.text.finish();
        out.extend_from_slice(format!("\n# ended: {} UTC\n", stamp(now_secs())).as_bytes());
        if let Err(e) = self.file.write_all(&out).and_then(|_| self.file.flush()) {
            warn!(error = %e, path = %self.path.display(), "gagal menutup session log");
        }
    }
}

/// Proses output remote di emulator sekaligus merekamnya. Saat merekam
/// dengan layar terakhir aktif, data dipecah tepat sebelum aplikasi layar
/// penuh keluar, agar isi layarnya masih bisa diambil dari emulator.
pub fn process_and_record(backend: &dyn TerminalBackend, slot: &LogSlot, data: &[u8]) {
    let Ok(mut g) = slot.lock() else {
        backend.process(data);
        return;
    };
    let Some(log) = g.as_mut() else {
        backend.process(data);
        return;
    };
    if !log.last_screen {
        backend.process(data);
        if let Err(e) = log.write(data) {
            warn!(error = %e, path = %log.path().display(), "session log dihentikan");
            *g = None;
        }
        return;
    }
    let mut pos = 0;
    let res: std::io::Result<()> = (|| {
        loop {
            let (out, split) = log.text.feed_split(&data[pos..]);
            if !out.is_empty() {
                log.file.write_all(&out)?;
                log.dirty = true;
            }
            let Some(i) = split else {
                backend.process(&data[pos..]);
                if log.text.in_alt_screen() {
                    log.alt_snapshot = Some(screen_text(backend));
                }
                return Ok(());
            };
            // Layar sebelum chunk ini lebih baik daripada layar saat keluar:
            // aplikasi seperti vim menulis pesan dan newline di baris bawah
            // tepat sebelum keluar, sehingga layarnya bergulir satu baris.
            // Bila aplikasi masuk dan keluar dalam satu chunk, ambil layar
            // saat ini (emulator masih di layar alternatif).
            backend.process(&data[pos..pos + i]);
            let screen = log
                .alt_snapshot
                .take()
                .unwrap_or_else(|| screen_text(backend));
            log.screen(&screen)?;
            let out = log.text.feed(&data[pos + i..pos + i + 1]);
            log.file.write_all(&out)?;
            backend.process(&data[pos + i..pos + i + 1]);
            pos += i + 1;
        }
    })();
    if let Err(e) = res {
        warn!(error = %e, path = %log.path().display(), "session log dihentikan");
        *g = None;
        if pos < data.len() {
            backend.process(&data[pos..]);
        }
    }
}

/// Isi layar emulator (layar alternatif bila aktif) sebagai teks.
fn screen_text(backend: &dyn TerminalBackend) -> String {
    let (cols, rows) = backend.size();
    backend.text((0, 0), (rows as i32 - 1, cols.saturating_sub(1)))
}

#[cfg(test)]
/// Tulis ke slot bila sedang merekam. Bila gagal (mis. disk penuh), rekaman
/// dihentikan agar tidak mencoba terus.
pub fn record(slot: &LogSlot, bytes: &[u8]) {
    let Ok(mut g) = slot.lock() else { return };
    if let Some(log) = g.as_mut()
        && let Err(e) = log.write(bytes)
    {
        warn!(error = %e, path = %log.path().display(), "session log dihentikan");
        *g = None;
    }
}

/// Flush berkala dari task sesi.
pub fn flush(slot: &LogSlot) {
    let Ok(mut g) = slot.lock() else { return };
    if let Some(log) = g.as_mut()
        && let Err(e) = log.flush()
    {
        warn!(error = %e, path = %log.path().display(), "session log dihentikan");
        *g = None;
    }
}

impl crate::app::App {
    /// Mulai merekam pane `id` ke file baru. Mengembalikan path-nya; error
    /// berupa teks huruf kecil untuk `Failed to start session log: …`.
    fn start_log(&mut self, id: PaneId) -> Result<PathBuf, String> {
        let logs = self.paths.session_logs_dir();
        let last = self.settings.log_fullscreen == shelm_core::LogFullscreen::Last;
        let p = self.pane_mut(id).ok_or("pane is closed")?;
        let prev = p.log_resume.take();
        let log = SessionLog::create(
            &logs,
            p.source.id(),
            &p.name,
            &p.target,
            id,
            prev.as_deref(),
        )
        .map_err(|e| e.to_string())?
        .with_last_screen(last);
        let path = log.path().to_path_buf();
        *p.log.lock().map_err(|_| "internal error")? = Some(log);
        Ok(path)
    }

    /// `^a g`: nyalakan / matikan rekaman di pane aktif.
    pub(crate) fn toggle_log(&mut self) {
        let Some(p) = self.active_tab().and_then(|t| t.focused()) else {
            return;
        };
        let id = p.id;
        if p.kind != PaneKind::Terminal || matches!(p.state, PaneState::Ended { .. }) {
            self.flash("Session log needs a connected terminal pane", true);
            return;
        }
        let stopped = p.log.lock().ok().and_then(|mut g| g.take());
        if let Some(log) = stopped {
            let path = log.path().display().to_string();
            drop(log); // tulis penanda akhir
            if let Some(p) = self.pane_mut(id) {
                p.log_off = true;
            }
            self.flash(
                format!("Session log stopped: {}", short_path(&path, 60)),
                false,
            );
            return;
        }
        match self.start_log(id) {
            Ok(path) => {
                if let Some(p) = self.pane_mut(id) {
                    p.log_off = false;
                }
                let path = path.display().to_string();
                self.flash(
                    format!("Session log started: {}", short_path(&path, 60)),
                    false,
                );
            }
            Err(e) => self.flash(format!("Failed to start session log: {e}"), true),
        }
    }

    /// Setelah pane tersambung: rekam otomatis bila host `log = true`, belum
    /// merekam, dan user tidak mematikannya di pane ini.
    pub(crate) fn auto_log(&mut self, id: PaneId) {
        let Some(p) = self.pane_mut(id) else { return };
        let idle = p.log.lock().map(|g| g.is_none()).unwrap_or(false);
        // Pane yang dipulihkan dari sesi yang sedang merekam (M45), juga yang
        // dinyalakan manual: rekam lagi ke file baru.
        let resume = p.log_resume.is_some() && !p.log_off;
        if p.kind != PaneKind::Terminal || !(p.target.log || resume) || p.log_off || !idle {
            p.log_resume = None;
            return;
        }
        match self.start_log(id) {
            Ok(path) if resume => self.flash(
                format!(
                    "Session log resumed in a new file: {}",
                    short_path(&path.display().to_string(), 60)
                ),
                false,
            ),
            Ok(_) => {}
            Err(e) if resume => self.flash(format!("Failed to resume session log: {e}"), true),
            Err(e) => self.flash(format!("Failed to start session log: {e}"), true),
        }
    }

    /// Tutup semua log (saat keluar), sebelum koneksi diputus.
    pub(crate) fn close_logs(&mut self) {
        for p in self.tabs.iter().flat_map(|t| &t.panes) {
            if let Ok(mut g) = p.log.lock() {
                g.take();
            }
        }
    }
}

/// Pane sedang merekam.
pub fn is_logging(slot: &LogSlot) -> bool {
    slot.lock().map(|g| g.is_some()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> HostTarget {
        HostTarget {
            host: "10.0.0.5".into(),
            port: 22,
            user: "root".into(),
            ..Default::default()
        }
    }

    #[test]
    fn writes_clean_text_with_header_and_footer() {
        let dir = tempfile::tempdir().unwrap();
        let slot: LogSlot = Arc::new(Mutex::new(Some(
            SessionLog::create(dir.path(), "web/../prod", "Web prod", &target(), 7, None).unwrap(),
        )));
        let path = slot.lock().unwrap().as_ref().unwrap().path().to_path_buf();
        assert!(path.starts_with(dir.path().join("web_.._prod")));
        assert!(
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with("Z-p7.log")
        );
        record(&slot, b"\x1b[32m$ ls\x1b[0m\r\nfile.txt\r\n$ ");
        flush(&slot);
        let mid = std::fs::read_to_string(&path).unwrap();
        assert!(mid.contains("# host: Web prod (root@10.0.0.5:22)"));
        assert!(mid.ends_with("\n$ ls\nfile.txt\n"), "{mid:?}");
        // Menutup log (drop) menulis sisa baris dan penanda akhir.
        *slot.lock().unwrap() = None;
        let done = std::fs::read_to_string(&path).unwrap();
        assert!(done.contains("file.txt\n$\n\n# ended: "), "{done:?}");
    }

    fn run_fullscreen(last: bool) -> String {
        let dir = tempfile::tempdir().unwrap();
        let log = SessionLog::create(dir.path(), "web", "web", &target(), 1, None)
            .unwrap()
            .with_last_screen(last);
        let path = log.path().to_path_buf();
        let slot: LogSlot = Arc::new(Mutex::new(Some(log)));
        let (b, _ch) = shelm_term::AlacrittyBackend::new(20, 5);
        // Prompt, buka "vim", gambar isi, lalu keluar; dipecah di tengah
        // sequence keluar agar batas chunk ikut teruji.
        process_and_record(
            &b,
            &slot,
            b"$ vim\r\n\x1b[?1049h\x1b[2J\x1b[Hline one\r\nline two   ",
        );
        process_and_record(&b, &slot, b"\x1b[?10");
        process_and_record(&b, &slot, b"49l$ ls\r\n");
        assert!(!b.input_mode().alt_screen);
        *slot.lock().unwrap() = None;
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn last_screen_survives_scroll_on_exit() {
        let dir = tempfile::tempdir().unwrap();
        let log = SessionLog::create(dir.path(), "web", "web", &target(), 1, None).unwrap();
        let path = log.path().to_path_buf();
        let slot: LogSlot = Arc::new(Mutex::new(Some(log)));
        let (b, _ch) = shelm_term::AlacrittyBackend::new(20, 3);
        // Layar 3 baris penuh; saat keluar, pesan di baris bawah + newline
        // menggulung "top" keluar layar (seperti vim saat :wq).
        process_and_record(&b, &slot, b"\x1b[?1049h\x1b[Htop\r\n~\r\n~");
        process_and_record(&b, &slot, b"\r\x1b[K\"x\" written\r\n\x1b[?1049l$ ");
        *slot.lock().unwrap() = None;
        let text = std::fs::read_to_string(path).unwrap();
        assert!(
            text.contains(&format!("{LAST_SCREEN_MARK}\ntop\n~\n~\n{LAST_SCREEN_END}")),
            "{text}"
        );
    }

    #[test]
    fn fullscreen_last_screen_is_recorded() {
        let log = run_fullscreen(true);
        let body = log.split("\n\n").nth(1).unwrap();
        assert_eq!(
            body,
            format!(
                "$ vim\n{}\n{LAST_SCREEN_MARK}\nline one\nline two\n{LAST_SCREEN_END}\n$ ls",
                shelm_term::logtext::FULLSCREEN_MARK
            )
        );
        let off = run_fullscreen(false);
        assert!(!off.contains(LAST_SCREEN_MARK));
        assert!(off.contains("full-screen app"));
        assert!(off.contains("$ ls\n"));
    }

    #[cfg(unix)]
    #[test]
    fn continued_log_is_a_new_file_that_names_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let old = SessionLog::create(dir.path(), "web", "web", &target(), 1, None).unwrap();
        let old_path = old.path().to_path_buf();
        drop(old);
        let before = std::fs::read_to_string(&old_path).unwrap();
        let p = old_path.display().to_string();
        let new = SessionLog::create(dir.path(), "web", "web", &target(), 1, Some(&p)).unwrap();
        assert_ne!(new.path(), old_path, "file lama tidak dipakai ulang");
        let head = std::fs::read_to_string(new.path()).unwrap();
        assert!(head.contains(&format!("# continued from: {p}\n")), "{head}");
        drop(new);
        assert_eq!(
            std::fs::read_to_string(&old_path).unwrap(),
            before,
            "file lama tidak berubah"
        );
        let unknown = SessionLog::create(dir.path(), "web", "web", &target(), 2, Some("")).unwrap();
        let head = std::fs::read_to_string(unknown.path()).unwrap();
        assert!(head.contains("# continued from an earlier session\n"));
    }

    #[test]
    fn file_is_private_and_names_do_not_collide() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let a = SessionLog::create(dir.path(), "web", "web", &target(), 1, None).unwrap();
        let b = SessionLog::create(dir.path(), "web", "web", &target(), 1, None).unwrap();
        assert_ne!(a.path(), b.path());
        let mode = std::fs::metadata(a.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let dmode = std::fs::metadata(dir.path().join("web"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(dmode & 0o777, 0o700);
    }

    #[test]
    fn stamp_format() {
        assert_eq!(stamp(1_766_000_000), "2025-12-17 19:33:20");
    }
}
