//! Pane SFTP: browser dua panel (lokal | remote) ala Midnight Commander.

mod jobs;
mod keys;

pub(crate) use jobs::Job;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

use shelm_ssh::Connection;
use shelm_ssh::files::{self, FileEntry, Fs, Item, Progress};

use crate::edit::{EditJob, PushOutcome};
use crate::textinput::LineInput;

pub const LOCAL: usize = 0;
pub const REMOTE: usize = 1;

pub struct Panel {
    pub fs: Fs,
    pub cwd: String,
    pub entries: Vec<FileEntry>,
    pub selected: usize,
    pub marked: BTreeSet<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub filter: String,
    /// Pilih entri ini setelah daftar dimuat (mis. dir asal saat naik).
    pub(crate) select_after: Option<String>,
}

/// Baris yang tampil di panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Up,
    Entry(usize),
}

impl Panel {
    fn new(fs: Fs, cwd: String) -> Self {
        Self {
            fs,
            cwd,
            entries: Vec::new(),
            selected: 0,
            marked: BTreeSet::new(),
            loading: true,
            error: None,
            filter: String::new(),
            select_after: None,
        }
    }

    pub fn rows(&self, show_hidden: bool) -> Vec<Row> {
        let mut rows = Vec::new();
        if self.cwd != "/" {
            rows.push(Row::Up);
        }
        let f = self.filter.to_lowercase();
        rows.extend(
            self.entries
                .iter()
                .enumerate()
                .filter(|(_, e)| show_hidden || !e.name.starts_with('.'))
                .filter(|(_, e)| f.is_empty() || e.name.to_lowercase().contains(&f))
                .map(|(i, _)| Row::Entry(i)),
        );
        rows
    }

    fn current(&self, show_hidden: bool) -> Option<Row> {
        self.rows(show_hidden).get(self.selected).copied()
    }

    fn item(&self, e: &FileEntry) -> Item {
        Item {
            path: files::join(&self.cwd, &e.name),
            is_dir: e.is_dir && !e.is_link,
            size: e.size,
        }
    }

    /// Item yang dioperasikan: yang ditandai, atau yang dipilih.
    fn targets(&self, show_hidden: bool) -> Vec<Item> {
        if !self.marked.is_empty() {
            return self
                .entries
                .iter()
                .filter(|e| self.marked.contains(&e.name))
                .map(|e| self.item(e))
                .collect();
        }
        match self.current(show_hidden) {
            Some(Row::Entry(i)) => vec![self.item(&self.entries[i])],
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferState {
    Running,
    Done,
    Failed(String),
}

pub struct Transfer {
    pub id: u64,
    pub upload: bool,
    pub label: String,
    pub progress: Arc<Progress>,
    pub started: Instant,
    pub finished: Option<Instant>,
    pub state: TransferState,
    dst_side: usize,
    dst_dir: String,
}

pub enum SftpInput {
    Mkdir(LineInput),
    Rename {
        from: String,
        input: LineInput,
    },
    Filter(LineInput),
    ConfirmDelete(Vec<Item>),
    ConfirmOverwrite {
        items: Vec<Item>,
        clash: usize,
    },
    Chmod {
        items: Vec<Item>,
        input: LineInput,
    },
    /// File di server berubah sejak dibuka untuk diedit.
    EditConflict(Box<EditJob>),
}

pub struct SftpView {
    pub conn: Arc<Connection>,
    pub host_label: String,
    pub panels: [Panel; 2],
    pub active: usize,
    pub transfers: Vec<Transfer>,
    next_tid: u64,
    pub input: Option<SftpInput>,
    pub show_hidden: bool,
    remote_home: String,
    /// Viewer read-only yang sedang terbuka (menutupi kedua panel).
    pub viewer: Option<Box<crate::viewer::Viewer>>,
}

pub struct SftpReady {
    pub conn: Arc<Connection>,
    pub sftp: Arc<files::SftpSession>,
    pub remote_home: String,
}

pub enum SftpEvent {
    Listed {
        side: usize,
        path: String,
        result: Result<Vec<FileEntry>, String>,
    },
    OpDone {
        side: usize,
        result: Result<String, String>,
        select: Option<String>,
    },
    TransferDone {
        id: u64,
        result: Result<(), String>,
    },
    EditReady(Result<Box<EditJob>, String>),
    EditPushed(PushOutcome),
    /// File untuk viewer sudah dibaca.
    ViewReady(Result<Box<crate::viewer::Viewer>, String>),
}

impl SftpView {
    pub fn new(ready: SftpReady, host_label: String) -> Self {
        let local_home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        Self {
            conn: ready.conn,
            host_label,
            panels: [
                Panel::new(Fs::Local, local_home),
                Panel::new(Fs::Remote(ready.sftp), ready.remote_home.clone()),
            ],
            active: REMOTE,
            transfers: Vec::new(),
            next_tid: 1,
            input: None,
            show_hidden: false,
            remote_home: ready.remote_home,
            viewer: None,
        }
    }

    pub fn running(&self) -> bool {
        self.transfers
            .iter()
            .any(|t| t.state == TransferState::Running)
    }
}

/// Mode permission oktal 1–4 digit (`644`, `0755`, `4755`).
pub(crate) fn parse_mode(s: &str) -> Option<u32> {
    let s = s.trim();
    if s.is_empty() || s.len() > 4 || !s.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return None;
    }
    u32::from_str_radix(s, 8).ok()
}

/// "1.5 MB" dsb.
pub fn human_size(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

/// (tahun, bulan, hari, jam, menit, detik) UTC dari detik epoch.
pub fn utc_parts(secs: u64) -> (i64, i64, i64, u64, u64, u64) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Algoritma civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Zona waktu sistem (`TZ`, `/etc/localtime`), dibaca sekali. Bila gagal
/// dibaca, UTC.
fn local_tz() -> &'static jiff::tz::TimeZone {
    static TZ: std::sync::OnceLock<jiff::tz::TimeZone> = std::sync::OnceLock::new();
    TZ.get_or_init(|| jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC))
}

/// "YYYY-MM-DD HH:MM" di zona waktu lokal dari detik epoch.
pub fn format_time(secs: u64) -> String {
    format_time_in(secs, local_tz())
}

/// "YYYY-MM-DD HH:MM" di zona waktu `tz`.
pub fn format_time_in(secs: u64, tz: &jiff::tz::TimeZone) -> String {
    let Ok(ts) = jiff::Timestamp::from_second(secs.min(i64::MAX as u64) as i64) else {
        let (y, m, d, hh, mm, _) = utc_parts(secs);
        return format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}");
    };
    ts.to_zoned_datetime(tz.clone())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1536), "1.5 KB");
        assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
        let utc = jiff::tz::TimeZone::UTC;
        assert_eq!(format_time_in(0, &utc), "1970-01-01 00:00");
        assert_eq!(format_time_in(1_766_000_000, &utc), "2025-12-17 19:33");
        assert_eq!(format_time_in(951_782_400, &utc), "2000-02-29 00:00");
        // WIB (+07:00): melewati tengah malam ke hari berikutnya.
        let wib = jiff::tz::TimeZone::fixed(jiff::tz::offset(7));
        assert_eq!(format_time_in(1_766_000_000, &wib), "2025-12-18 02:33");
        // Nilai di luar jangkauan tidak panik (jatuh ke UTC).
        assert!(!format_time_in(u64::MAX, &wib).is_empty());
        // utc_parts tetap dipakai session log.
        assert_eq!(utc_parts(1_766_000_000), (2025, 12, 17, 19, 33, 20));
    }

    #[test]
    fn panel_rows_filter_and_targets() {
        let mut p = Panel::new(Fs::Local, "/home/x".into());
        let e = |name: &str, is_dir| FileEntry {
            name: name.into(),
            is_dir,
            is_link: false,
            size: 1,
            mtime: None,
            perms: None,
        };
        p.entries = vec![e("docs", true), e(".hidden", false), e("a.txt", false)];
        assert_eq!(p.rows(false), [Row::Up, Row::Entry(0), Row::Entry(2)]);
        assert_eq!(p.rows(true).len(), 4);
        p.filter = "TXT".into();
        assert_eq!(p.rows(false), [Row::Up, Row::Entry(2)]);
        p.filter.clear();
        p.selected = 1;
        assert_eq!(p.targets(false)[0].path, "/home/x/docs");
        p.marked.insert("a.txt".into());
        let t = p.targets(false);
        assert_eq!(
            (t.len(), t[0].path.as_str(), t[0].is_dir),
            (1, "/home/x/a.txt", false)
        );
        let root = Panel::new(Fs::Local, "/".into());
        assert!(!root.rows(true).contains(&Row::Up));
    }

    #[test]
    fn chmod_mode_parsing() {
        assert_eq!(parse_mode("644"), Some(0o644));
        assert_eq!(parse_mode(" 0755 "), Some(0o755));
        assert_eq!(parse_mode("4755"), Some(0o4755));
        for bad in ["8", "abc", "", "77777", "-1", "6 4"] {
            assert_eq!(parse_mode(bad), None, "{bad:?}");
        }
    }
}
