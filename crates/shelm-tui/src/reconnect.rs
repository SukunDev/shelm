//! Sambung ulang pane setelah koneksi SSH putus: hitungan mundur yang bisa
//! dibatalkan, dengan backoff. Pane yang memakai koneksi yang sama membentuk
//! satu grup: hanya satu yang login ulang, sisanya memakai koneksi barunya.

use std::sync::Arc;
use std::time::Duration;

use shelm_ssh::Connection;
use tokio::time::Instant;

use crate::session::Leftover;

/// Jumlah percobaan otomatis sebelum menyerah (lalu `r` manual).
pub const MAX_ATTEMPTS: u32 = 5;

/// Jeda sebelum percobaan berikutnya, setelah `done` percobaan:
/// 5, 10, 20, 40, lalu 60 detik.
pub fn delay(done: u32) -> Duration {
    Duration::from_secs((5u64 << done.min(4)).min(60))
}

/// Yang dipulihkan setelah tersambung lagi.
pub enum Resume {
    /// Emulator lama (scrollback tetap ada), bila tersedia.
    Terminal(Option<Leftover>),
    /// Direktori panel lokal dan remote.
    Sftp([String; 2]),
}

pub struct Lost {
    pub reason: String,
    /// Error percobaan terakhir yang gagal.
    pub last_error: Option<String>,
    /// Percobaan yang sudah dimulai.
    pub attempt: u32,
    /// Waktu percobaan berikutnya; `None` = sedang menyambung.
    pub retry_at: Option<Instant>,
    pub resume: Resume,
    /// Id grup: alamat koneksi lama, atau hash host untuk pemulihan sesi.
    group: usize,
    /// Koneksi lama tetap dipegang agar alamatnya tidak dipakai ulang
    /// selama grup ini masih ada.
    _old: Option<Arc<Connection>>,
}

impl Lost {
    pub fn new(reason: String, old: Arc<Connection>, resume: Resume, now: Instant) -> Self {
        Self {
            reason,
            last_error: None,
            attempt: 0,
            retry_at: Some(now + delay(0)),
            resume,
            group: Arc::as_ptr(&old) as usize,
            _old: Some(old),
        }
    }

    /// Pane hasil pemulihan snapshot atau workspace: langsung disambung
    /// (tanpa hitungan mundur), satu grup per host. `reason` tampil di kotak
    /// status pane.
    pub fn restored(group: usize, resume: Resume, now: Instant, reason: &str) -> Self {
        Self {
            reason: reason.into(),
            last_error: None,
            attempt: 0,
            retry_at: Some(now),
            resume,
            // Bit atas diset agar tidak bentrok dengan alamat koneksi.
            group: group | (1 << (usize::BITS - 1)),
            _old: None,
        }
    }

    /// Pane hasil pemulihan snapshot (bukan koneksi yang putus).
    pub fn is_restore(&self) -> bool {
        self.group & (1 << (usize::BITS - 1)) != 0 && self._old.is_none()
    }

    /// Id grup: pane dengan koneksi lama yang sama.
    pub fn group(&self) -> usize {
        self.group
    }

    /// Hitungan mundur sudah habis.
    pub fn due(&self, now: Instant) -> bool {
        self.retry_at.is_some_and(|t| t <= now)
    }

    /// Mulai satu percobaan.
    pub fn start_attempt(&mut self) {
        self.attempt += 1;
        self.retry_at = None;
    }

    /// Percobaan gagal: jadwalkan berikutnya. `false` bila batas tercapai.
    pub fn schedule_retry(&mut self, now: Instant) -> bool {
        if self.attempt >= MAX_ATTEMPTS {
            return false;
        }
        self.retry_at = Some(now + delay(self.attempt));
        true
    }

    /// Detik tersisa sebelum percobaan berikutnya (dibulatkan ke atas).
    pub fn seconds_left(&self, now: Instant) -> Option<u64> {
        self.retry_at
            .map(|t| t.saturating_duration_since(now).as_millis().div_ceil(1000) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_schedule() {
        let secs: Vec<u64> = (0..7).map(|n| delay(n).as_secs()).collect();
        assert_eq!(secs, [5, 10, 20, 40, 60, 60, 60]);
    }

    #[test]
    fn countdown_and_seconds_left() {
        let now = Instant::now();
        let at = Some(now + Duration::from_millis(4200));
        let l = Lost {
            reason: String::new(),
            last_error: None,
            attempt: 0,
            retry_at: at,
            resume: Resume::Sftp(Default::default()),
            group: 1,
            _old: None,
        };
        assert_eq!(l.seconds_left(now), Some(5));
        assert!(!l.due(now));
        assert!(l.due(now + Duration::from_secs(5)));
    }

    #[test]
    fn attempts_stop_at_limit() {
        let now = Instant::now();
        let mut l = Lost {
            reason: String::new(),
            last_error: None,
            attempt: 0,
            retry_at: Some(now),
            resume: Resume::Terminal(None),
            group: 1,
            _old: None,
        };
        let mut waits = Vec::new();
        loop {
            l.start_attempt();
            assert!(l.retry_at.is_none());
            assert!(!l.due(now));
            if !l.schedule_retry(now) {
                break;
            }
            waits.push(l.seconds_left(now).unwrap());
        }
        assert_eq!(l.attempt, MAX_ATTEMPTS);
        assert_eq!(waits, [10, 20, 40, 60]);
    }
}
