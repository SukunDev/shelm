//! Specs VPS: probe di background setiap koneksi baru (dibatasi per host),
//! cache ke `specs.json`, dan baris-baris bagian "Server" di detail host.

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use shelm_core::HostSpecs;
use shelm_core::specs::{parse_probe, probe_command};
use shelm_ssh::Connection;
use tracing::debug;

use crate::app::App;
use crate::session::AppEvent;

/// Jeda minimum antar-probe untuk host yang sama.
const MIN_INTERVAL: u64 = 10 * 60;
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl App {
    pub(crate) fn on_conn_up(&mut self, host: String, conn: Weak<Connection>) {
        // Catat "terakhir connect" untuk kartu host.
        if self.file.hosts.contains_key(&host) {
            let now = now_secs();
            self.recent.hosts.insert(host.clone(), now);
            self.list.set_last_used(&host, now);
            if let Err(e) = self.recent.save(&self.paths.recent_file()) {
                debug!("gagal menyimpan recent.json: {e:#}");
            }
        }
        let fresh = self.specs.hosts.get(&host).is_some_and(|s| {
            s.error.is_none() && now_secs().saturating_sub(s.fetched_at) < MIN_INTERVAL
        });
        if fresh || self.specs_inflight.contains(&host) {
            debug!(host, "probe specs dilewati");
            return;
        }
        // Arc hanya dipegang selama exec, agar penutupan koneksi berbasis
        // `strong_count` tetap bekerja.
        let Some(conn) = conn.upgrade() else { return };
        self.specs_inflight.insert(host.clone());
        let tx = self.tx.clone();
        debug!(host, "probe specs");
        tokio::spawn(async move {
            let out = Arc::new(Mutex::new(Vec::new()));
            let res = tokio::time::timeout(
                PROBE_TIMEOUT,
                shelm_ssh::exec::exec(&conn, &probe_command(), out.clone()),
            )
            .await;
            drop(conn);
            let text = String::from_utf8_lossy(&out.lock().map(|o| o.clone()).unwrap_or_default())
                .into_owned();
            let mut specs = parse_probe(&text);
            specs.error = match res {
                Err(_) => Some("timed out".into()),
                Ok(Err(e)) => Some(format!("{e:#}")),
                Ok(Ok(_)) if specs.os.is_none() && specs.kernel.is_none() => {
                    Some("unrecognized output".into())
                }
                Ok(Ok(_)) => None,
            };
            specs.fetched_at = now_secs();
            let _ = tx.send(AppEvent::Specs(host, Box::new(specs))).await;
        });
    }

    pub(crate) fn on_specs(&mut self, host: String, specs: HostSpecs) {
        self.specs_inflight.remove(&host);
        // Gagal mengambil tidak menimpa data bagus yang sudah ada.
        if specs.error.is_some()
            && self
                .specs
                .hosts
                .get(&host)
                .is_some_and(|s| s.error.is_none())
        {
            return;
        }
        // Host yang sudah dihapus tidak perlu disimpan.
        if !self.file.hosts.contains_key(&host) {
            return;
        }
        self.specs.hosts.insert(host, specs);
        if let Err(e) = self.specs.save(&self.paths.specs_file()) {
            debug!("gagal menyimpan specs: {e:#}");
        }
    }

    pub(crate) fn forget_specs(&mut self, host: &str) {
        if self.recent.hosts.remove(host).is_some() {
            let _ = self.recent.save(&self.paths.recent_file());
        }
        if self.specs.hosts.remove(host).is_some() {
            let _ = self.specs.save(&self.paths.specs_file());
        }
    }
}

/// `3982620` kB → `3.8 GB`; di bawah 1 GB ditulis dalam MB.
pub(crate) fn fmt_kb(kb: u64) -> String {
    let mb = kb as f64 / 1024.0;
    if mb < 1024.0 {
        return format!("{} MB", mb.round() as u64);
    }
    let gb = mb / 1024.0;
    let s = if gb < 10.0 {
        format!("{gb:.1}")
    } else {
        format!("{}", gb.round() as u64)
    };
    format!("{s} GB")
}

/// Durasi ringkas: `12d`, `5h`, `3m`; di bawah semenit `just now`.
pub(crate) fn fmt_duration(secs: u64) -> String {
    match secs {
        s if s >= 86_400 => format!("{}d", s / 86_400),
        s if s >= 3_600 => format!("{}h", s / 3_600),
        s if s >= 60 => format!("{}m", s / 60),
        _ => "just now".into(),
    }
}

/// Waktu relatif: `just now`, `5m ago`, `3d ago`.
pub(crate) fn ago(secs: u64) -> String {
    if secs < 60 {
        "just now".into()
    } else {
        format!("{} ago", fmt_duration(secs))
    }
}

pub(crate) fn fmt_ago(fetched_at: u64, now: u64) -> String {
    format!("fetched {}", ago(now.saturating_sub(fetched_at)))
}

/// Batang pemakaian sepanjang `width` sel.
pub(crate) fn bar(used: u64, total: u64, width: usize) -> (String, String, u64) {
    let pct = (used.saturating_mul(100))
        .checked_div(total)
        .unwrap_or(0)
        .min(100);
    let fill = ((pct as usize * width) + 50) / 100;
    ("█".repeat(fill), "░".repeat(width - fill), pct)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes_and_durations() {
        assert_eq!(fmt_kb(3982620), "3.8 GB");
        assert_eq!(fmt_kb(41152736), "39 GB");
        assert_eq!(fmt_kb(524288), "512 MB");
        assert_eq!(fmt_duration(1036800), "12d");
        assert_eq!(fmt_duration(7200), "2h");
        assert_eq!(fmt_duration(30), "just now");
        assert_eq!(ago(59), "just now");
        assert_eq!(ago(300), "5m ago");
        assert_eq!(ago(3 * 86_400 + 5), "3d ago");
        assert_eq!(fmt_ago(1000, 1030), "fetched just now");
        assert_eq!(fmt_ago(1000, 1000 + 300), "fetched 5m ago");
    }

    #[test]
    fn bar_fills_by_percent() {
        assert_eq!(bar(32, 100, 10), ("███".into(), "░░░░░░░".into(), 32));
        assert_eq!(bar(5, 0, 10).2, 0);
        assert_eq!(bar(200, 100, 10).2, 100);
    }
}
