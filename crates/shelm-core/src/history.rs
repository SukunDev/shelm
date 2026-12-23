//! Riwayat koneksi (M46): `~/.local/state/shelm/history.jsonl`.
//!
//! Satu event per baris (append-only, aman bila shelm crash di tengah):
//! `start` saat pane tersambung, `end` saat sesi berakhir, `fail` untuk
//! connect yang gagal. Event digabung per `id` menjadi [`Record`].
//!
//! Yang disimpan hanya host (id, nama tampilan, `user@alamat:port`), jenis
//! pane, waktu, dan status. **Tidak pernah** password, passphrase, key, atau
//! isi sesi. Alasan gagal dipangkas ke satu baris pendek.
//!
//! Ukuran dibatasi: [`MAX_RECORDS`] record terbaru, dan record yang lebih tua
//! dari `log_retention_days` dibuang saat shelm dibuka ([`compact`]).

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Jumlah record maksimum yang disimpan.
pub const MAX_RECORDS: usize = 1000;
/// Panjang maksimum alasan gagal.
const MAX_REASON: usize = 160;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Terminal,
    Sftp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "ev")]
pub enum Event {
    Start {
        id: u64,
        at: u64,
        host: String,
        name: String,
        addr: String,
        kind: Kind,
    },
    End {
        id: u64,
        at: u64,
        status: EndStatus,
    },
    Fail {
        id: u64,
        at: u64,
        host: String,
        name: String,
        addr: String,
        kind: Kind,
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EndStatus {
    /// Ditutup user atau shell selesai (`exit`), atau shelm ditutup.
    Closed,
    /// Koneksi putus.
    Disconnected,
}

/// Status satu record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Belum ada event akhir: masih tersambung, atau shelm berhenti mendadak.
    Open,
    Closed,
    Disconnected,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub id: u64,
    pub host: String,
    pub name: String,
    pub addr: String,
    pub kind: Kind,
    pub started: u64,
    pub ended: Option<u64>,
    pub status: Status,
}

impl Record {
    /// Durasi dalam detik (hanya bila sudah berakhir).
    pub fn duration(&self) -> Option<u64> {
        self.ended.map(|e| e.saturating_sub(self.started))
    }
}

/// Alasan gagal: baris pertama, tanpa karakter kontrol, maksimal
/// [`MAX_REASON`] karakter.
pub fn short_reason(err: &str) -> String {
    let line: String = err
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let mut out: String = line.trim().chars().take(MAX_REASON).collect();
    if line.trim().chars().count() > MAX_REASON {
        out.push('…');
    }
    out
}

/// Tambahkan satu event (file dibuat 0600 bila belum ada).
pub fn append(path: &Path, ev: &Event) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).ok();
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("failed to open {}", path.display()))?;
    let mut line = serde_json::to_vec(ev)?;
    line.push(b'\n');
    f.write_all(&line)?;
    Ok(())
}

/// Gabungkan event menjadi record, terbaru di depan. Baris rusak dilewati.
pub fn records(src: &str) -> Vec<Record> {
    let mut order: Vec<u64> = Vec::new();
    let mut map: HashMap<u64, Record> = HashMap::new();
    for line in src.lines() {
        let Ok(ev) = serde_json::from_str::<Event>(line) else {
            continue;
        };
        match ev {
            Event::Start {
                id,
                at,
                host,
                name,
                addr,
                kind,
            } => {
                if map.contains_key(&id) {
                    continue;
                }
                order.push(id);
                map.insert(
                    id,
                    Record {
                        id,
                        host,
                        name,
                        addr,
                        kind,
                        started: at,
                        ended: None,
                        status: Status::Open,
                    },
                );
            }
            Event::End { id, at, status } => {
                if let Some(r) = map.get_mut(&id)
                    && r.status == Status::Open
                {
                    r.ended = Some(at);
                    r.status = match status {
                        EndStatus::Closed => Status::Closed,
                        EndStatus::Disconnected => Status::Disconnected,
                    };
                }
            }
            Event::Fail {
                id,
                at,
                host,
                name,
                addr,
                kind,
                reason,
            } => {
                if map.contains_key(&id) {
                    continue;
                }
                order.push(id);
                map.insert(
                    id,
                    Record {
                        id,
                        host,
                        name,
                        addr,
                        kind,
                        started: at,
                        ended: Some(at),
                        status: Status::Failed(reason),
                    },
                );
            }
        }
    }
    let mut out: Vec<Record> = order.into_iter().filter_map(|id| map.remove(&id)).collect();
    out.sort_by(|a, b| b.started.cmp(&a.started).then(b.id.cmp(&a.id)));
    out
}

/// Baca riwayat; file yang tidak ada = kosong.
pub fn load(path: &Path) -> Vec<Record> {
    std::fs::read_to_string(path)
        .map(|s| records(&s))
        .unwrap_or_default()
}

fn events_of(r: &Record) -> Vec<Event> {
    match &r.status {
        Status::Failed(reason) => vec![Event::Fail {
            id: r.id,
            at: r.started,
            host: r.host.clone(),
            name: r.name.clone(),
            addr: r.addr.clone(),
            kind: r.kind.clone(),
            reason: reason.clone(),
        }],
        st => {
            let mut v = vec![Event::Start {
                id: r.id,
                at: r.started,
                host: r.host.clone(),
                name: r.name.clone(),
                addr: r.addr.clone(),
                kind: r.kind.clone(),
            }];
            if let (Some(at), Some(status)) = (
                r.ended,
                match st {
                    Status::Closed => Some(EndStatus::Closed),
                    Status::Disconnected => Some(EndStatus::Disconnected),
                    _ => None,
                },
            ) {
                v.push(Event::End {
                    id: r.id,
                    at,
                    status,
                });
            }
            v
        }
    }
}

/// Tulis ulang file: hanya `keep` record terbaru yang dimulai sejak
/// `min_started` (detik epoch). Record yang masih `Open` dan lebih tua dari
/// `min_started` juga dibuang (shelm berhenti mendadak).
pub fn compact(path: &Path, keep: usize, min_started: u64) -> Result<usize> {
    let all = load(path);
    let before = all.len();
    let mut kept: Vec<Record> = all
        .into_iter()
        .filter(|r| r.started >= min_started)
        .take(keep)
        .collect();
    if kept.len() == before {
        return Ok(0);
    }
    kept.reverse();
    let mut body = Vec::new();
    for r in &kept {
        for ev in events_of(r) {
            body.extend(serde_json::to_vec(&ev)?);
            body.push(b'\n');
        }
    }
    crate::persist::write_private_atomic(path, &[&body])?;
    Ok(before - kept.len())
}

/// Hapus semua riwayat.
pub fn clear(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("failed to delete {}", path.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(id: u64, at: u64) -> Event {
        Event::Start {
            id,
            at,
            host: "web".into(),
            name: "Web".into(),
            addr: "root@10.0.0.5:22".into(),
            kind: Kind::Terminal,
        }
    }

    #[test]
    fn merge_events_newest_first() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("history.jsonl");
        append(&p, &start(1, 100)).unwrap();
        append(&p, &start(2, 200)).unwrap();
        append(
            &p,
            &Event::End {
                id: 1,
                at: 160,
                status: EndStatus::Closed,
            },
        )
        .unwrap();
        append(
            &p,
            &Event::Fail {
                id: 3,
                at: 300,
                host: "db".into(),
                name: "DB".into(),
                addr: "u@db:22".into(),
                kind: Kind::Sftp,
                reason: short_reason("connection refused\nmore"),
            },
        )
        .unwrap();
        std::fs::OpenOptions::new()
            .append(true)
            .open(&p)
            .unwrap()
            .write_all(b"rusak\n")
            .unwrap();
        let r = load(&p);
        assert_eq!(r.iter().map(|r| r.id).collect::<Vec<_>>(), [3, 2, 1]);
        assert_eq!(r[0].status, Status::Failed("connection refused".into()));
        assert_eq!(r[1].status, Status::Open);
        assert_eq!(r[1].duration(), None);
        assert_eq!(
            (r[2].status.clone(), r[2].duration()),
            (Status::Closed, Some(60))
        );
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn compact_keeps_newest_within_age_and_clear() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("history.jsonl");
        for i in 0..10u64 {
            append(&p, &start(i, 1000 + i)).unwrap();
            append(
                &p,
                &Event::End {
                    id: i,
                    at: 1000 + i + 5,
                    status: EndStatus::Disconnected,
                },
            )
            .unwrap();
        }
        // Hanya yang dimulai sejak 1003, maksimal 4 record.
        assert_eq!(compact(&p, 4, 1003).unwrap(), 6);
        let r = load(&p);
        assert_eq!(r.iter().map(|r| r.id).collect::<Vec<_>>(), [9, 8, 7, 6]);
        assert!(
            r.iter()
                .all(|r| r.status == Status::Disconnected && r.duration() == Some(5))
        );
        assert_eq!(compact(&p, 4, 0).unwrap(), 0, "tidak ada yang berubah");
        clear(&p).unwrap();
        assert!(load(&p).is_empty());
        clear(&p).unwrap();
    }

    #[test]
    fn reason_is_one_short_line() {
        assert_eq!(short_reason("  a\u{1b}b \nsecond"), "ab");
        let long = "x".repeat(400);
        assert_eq!(short_reason(&long).chars().count(), MAX_REASON + 1);
    }
}
