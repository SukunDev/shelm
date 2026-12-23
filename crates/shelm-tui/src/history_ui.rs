//! Riwayat koneksi (M46): pencatatan per pane dan panel riwayat.
//!
//! Setiap pane terminal / SFTP yang tersambung mendapat satu record: dimulai
//! saat tersambung, diakhiri saat ditutup (`closed`) atau putus
//! (`disconnected`). Connect yang gagal dicatat sebagai `failed` dengan
//! alasan singkat. Lihat [`shelm_core::history`] untuk format dan batasnya.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use shelm_core::history::{self, EndStatus, Event, Kind, Record};

use crate::app::{App, Modal};
use crate::hostlist::Source;
use crate::layout::PaneId;
use crate::specs_ui::now_secs;
use crate::tabs::PaneKind;
use crate::textinput::LineInput;

/// Record yang sedang terbuka per pane.
pub type OpenHistory = HashMap<PaneId, u64>;

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Id unik lintas jalan: milidetik × 1000 + urutan dalam proses.
fn new_id() -> u64 {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    ms * 1000 + SEQ.fetch_add(1, Ordering::Relaxed) % 1000
}

pub struct HistoryPanel {
    pub records: Vec<Record>,
    /// Record yang masih tersambung di shelm ini. Record `Open` lain berasal
    /// dari shelm yang berhenti mendadak (atau shelm lain): `unknown`.
    pub live: std::collections::HashSet<u64>,
    pub filter: LineInput,
    pub selected: usize,
    /// Menunggu konfirmasi hapus semua.
    pub confirm_clear: bool,
}

impl HistoryPanel {
    /// Record yang cocok dengan filter (nama, alamat, status).
    pub fn visible(&self) -> Vec<&Record> {
        let q = self.filter.text().trim().to_lowercase();
        self.records
            .iter()
            .filter(|r| {
                q.is_empty()
                    || q.split_whitespace().all(|t| {
                        r.name.to_lowercase().contains(t)
                            || r.addr.to_lowercase().contains(t)
                            || status_label(r, &self.live).contains(t)
                    })
            })
            .collect()
    }
}

/// Teks status untuk daftar dan pencarian.
pub fn status_label(r: &Record, live: &std::collections::HashSet<u64>) -> String {
    match &r.status {
        history::Status::Open if live.contains(&r.id) => "open".into(),
        history::Status::Open => "unknown".into(),
        history::Status::Closed => "closed".into(),
        history::Status::Disconnected => "disconnected".into(),
        history::Status::Failed(_) => "failed".into(),
    }
}

impl App {
    fn history_path(&self) -> std::path::PathBuf {
        self.paths.history_file()
    }

    fn history_write(&self, ev: &Event) {
        if let Err(e) = history::append(&self.history_path(), ev) {
            tracing::warn!(error = %e, "gagal menulis riwayat koneksi");
        }
    }

    /// Data host pane untuk record: (id host, nama, `user@host:port`, jenis).
    fn history_subject(&self, id: PaneId) -> Option<(String, String, String, Kind)> {
        let p = self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .find(|p| p.id == id)?;
        let kind = match p.kind {
            PaneKind::Terminal => Kind::Terminal,
            PaneKind::Sftp => Kind::Sftp,
            _ => return None,
        };
        let t = &p.target;
        Some((
            p.source.id().to_string(),
            p.name.clone(),
            format!("{}@{}:{}", t.user, t.host, t.port),
            kind,
        ))
    }

    /// Pane tersambung (terminal hidup atau SFTP siap).
    pub(crate) fn history_start(&mut self, id: PaneId) {
        if self.history_open.contains_key(&id) {
            return;
        }
        let Some((host, name, addr, kind)) = self.history_subject(id) else {
            return;
        };
        let rid = new_id();
        self.history_write(&Event::Start {
            id: rid,
            at: now_secs(),
            host,
            name,
            addr,
            kind,
        });
        self.history_open.insert(id, rid);
    }

    /// Sesi pane berakhir. Tidak berbuat apa-apa bila pane tidak tercatat.
    pub(crate) fn history_end(&mut self, id: PaneId, status: EndStatus) {
        if let Some(rid) = self.history_open.remove(&id) {
            self.history_write(&Event::End {
                id: rid,
                at: now_secs(),
                status,
            });
        }
    }

    /// Connect gagal (bukan percobaan sambung ulang di latar).
    pub(crate) fn history_fail(&mut self, id: PaneId, err: &str) {
        let Some((host, name, addr, kind)) = self.history_subject(id) else {
            return;
        };
        self.history_write(&Event::Fail {
            id: new_id(),
            at: now_secs(),
            host,
            name,
            addr,
            kind,
            reason: history::short_reason(err),
        });
    }

    /// Saat keluar: semua sesi yang masih terbuka ditutup.
    pub(crate) fn history_close_all(&mut self) {
        let ids: Vec<PaneId> = self.history_open.keys().copied().collect();
        for id in ids {
            self.history_end(id, EndStatus::Closed);
        }
    }

    /// Saat start: buang record lama (umur `log_retention_days`, maksimal
    /// [`history::MAX_RECORDS`]).
    pub(crate) fn history_compact(&self) {
        let min = self
            .settings
            .log_retention()
            .map(|age| now_secs().saturating_sub(age.as_secs()))
            .unwrap_or(0);
        match history::compact(&self.history_path(), history::MAX_RECORDS, min) {
            Ok(n) if n > 0 => tracing::info!(dibuang = n, "riwayat koneksi dipangkas"),
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "gagal memangkas riwayat koneksi"),
        }
    }

    pub(crate) fn open_history(&mut self) {
        self.modal = Some(Modal::History(HistoryPanel {
            records: history::load(&self.history_path()),
            live: self.history_open.values().copied().collect(),
            filter: LineInput::default(),
            selected: 0,
            confirm_clear: false,
        }));
    }

    pub(crate) fn history_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let Some(Modal::History(p)) = &mut self.modal else {
            return;
        };
        if p.confirm_clear {
            match k.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    p.confirm_clear = false;
                    match history::clear(&self.paths.history_file()) {
                        Ok(()) => {
                            p.records.clear();
                            p.selected = 0;
                            self.flash("Connection history cleared", false);
                        }
                        Err(e) => self.flash(format!("Failed to clear history: {e:#}"), true),
                    }
                }
                _ => p.confirm_clear = false,
            }
            return;
        }
        let n = p.visible().len();
        match k.code {
            KeyCode::Esc => self.modal = None,
            KeyCode::Up => p.selected = p.selected.saturating_sub(1),
            KeyCode::Down => p.selected = (p.selected + 1).min(n.saturating_sub(1)),
            KeyCode::PageUp => p.selected = p.selected.saturating_sub(10),
            KeyCode::PageDown => p.selected = (p.selected + 10).min(n.saturating_sub(1)),
            KeyCode::Char('d') if ctrl => {
                if !p.records.is_empty() {
                    p.confirm_clear = true;
                }
            }
            KeyCode::Enter => {
                let pick = p
                    .visible()
                    .get(p.selected)
                    .map(|r| (r.host.clone(), r.name.clone(), r.kind.clone()));
                let Some((host, name, kind)) = pick else {
                    return;
                };
                let src = Source::Shelm(host);
                match self.list.entries.iter().find(|e| e.source == src).cloned() {
                    // Buka jenis pane yang sama dengan record (shell / SFTP).
                    Some(entry) if kind == Kind::Sftp && entry.error.is_none() => {
                        self.modal = None;
                        self.sftp_in_new_tab(&entry);
                    }
                    Some(_) => {
                        self.modal = None;
                        self.connect_source(src);
                    }
                    None => self.flash(format!("Host \"{name}\" no longer exists"), true),
                }
            }
            _ => {
                p.filter.handle_key(&k);
                p.selected = 0;
            }
        }
    }
}

/// `3m 05s`, `2h 10m`, `45s`.
pub fn human_duration(secs: u64) -> String {
    match secs {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m {:02}s", s / 60, s % 60),
        s if s < 86_400 => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
        s => format!("{}d {:02}h", s / 86_400, s % 86_400 / 3600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(name: &str, status: history::Status) -> Record {
        Record {
            id: 1,
            host: name.to_lowercase(),
            name: name.into(),
            addr: format!("root@{name}:22"),
            kind: Kind::Terminal,
            started: 0,
            ended: None,
            status,
        }
    }

    #[test]
    fn filter_matches_name_address_and_status() {
        let p = HistoryPanel {
            live: Default::default(),
            records: vec![
                rec("Web", history::Status::Closed),
                rec("DB", history::Status::Failed("refused".into())),
            ],
            filter: LineInput::new("failed"),
            selected: 0,
            confirm_clear: false,
        };
        assert_eq!(p.visible().len(), 1);
        assert_eq!(p.visible()[0].name, "DB");
        let p = HistoryPanel {
            filter: LineInput::new("root@web"),
            ..p
        };
        assert_eq!(p.visible()[0].name, "Web");
    }

    #[test]
    fn durations() {
        assert_eq!(human_duration(45), "45s");
        assert_eq!(human_duration(185), "3m 05s");
        assert_eq!(human_duration(7_800), "2h 10m");
        assert_eq!(human_duration(90_000), "1d 01h");
        assert!(new_id() != new_id());
    }
}
