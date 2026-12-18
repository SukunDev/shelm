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
use shelm_term::logtext::TextLog;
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
}

impl SessionLog {
    /// Buat file log baru: `<logs>/<host>/<YYYY-MM-DD_HH-MM-SS>Z-p<pane>.log`.
    pub fn create(
        logs_dir: &Path,
        host_id: &str,
        host_name: &str,
        target: &HostTarget,
        pane: PaneId,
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
        };
        let header = format!(
            "# shelm session log\n# host: {host_name} ({}@{}:{})\n# started: {} UTC\n\n",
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
        let p = self.pane_mut(id).ok_or("pane is closed")?;
        let log = SessionLog::create(&logs, p.source.id(), &p.name, &p.target, id)
            .map_err(|e| e.to_string())?;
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
        if p.kind != PaneKind::Terminal || !p.target.log || p.log_off || !idle {
            return;
        }
        if let Err(e) = self.start_log(id) {
            self.flash(format!("Failed to start session log: {e}"), true);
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
            SessionLog::create(dir.path(), "web/../prod", "Web prod", &target(), 7).unwrap(),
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

    #[cfg(unix)]
    #[test]
    fn file_is_private_and_names_do_not_collide() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let a = SessionLog::create(dir.path(), "web", "web", &target(), 1).unwrap();
        let b = SessionLog::create(dir.path(), "web", "web", &target(), 1).unwrap();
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
