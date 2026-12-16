//! Specs VPS: probe di background setiap koneksi baru (dibatasi per host),
//! cache ke `specs.json`, dan baris-baris bagian "Server" di detail host.

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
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
                Err(_) => Some("waktu habis".into()),
                Ok(Err(e)) => Some(format!("{e:#}")),
                Ok(Ok(_)) if specs.os.is_none() && specs.kernel.is_none() => {
                    Some("keluaran tidak dikenali".into())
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
        if self.specs.hosts.remove(host).is_some() {
            let _ = self.specs.save(&self.paths.specs_file());
        }
    }
}

/// `3982620` kB → `3,8 GB`; di bawah 1 GB ditulis dalam MB.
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
    format!("{} GB", s.replace('.', ","))
}

/// Durasi ringkas: `12 hari`, `5 jam`, `3 mnt`.
pub(crate) fn fmt_duration(secs: u64) -> String {
    match secs {
        s if s >= 86_400 => format!("{} hari", s / 86_400),
        s if s >= 3_600 => format!("{} jam", s / 3_600),
        s if s >= 60 => format!("{} mnt", s / 60),
        _ => "baru saja".into(),
    }
}

pub(crate) fn fmt_ago(fetched_at: u64, now: u64) -> String {
    let d = now.saturating_sub(fetched_at);
    if d < 60 {
        "diambil baru saja".into()
    } else {
        format!("diambil {} lalu", fmt_duration(d))
    }
}

fn level_color(pct: u64) -> Color {
    match pct {
        p if p > 90 => Color::Red,
        p if p >= 70 => Color::Yellow,
        _ => Color::Green,
    }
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

/// Baris-baris bagian "Server" di panel detail.
pub(crate) fn spec_lines(
    s: &HostSpecs,
    now: u64,
    label: &dyn Fn(&str) -> Span<'static>,
) -> Vec<Line<'static>> {
    let dim = Style::new().fg(Color::DarkGray);
    let mut out = vec![Line::from(vec![
        label("Server"),
        Span::styled(fmt_ago(s.fetched_at, now), dim),
    ])];
    if let Some(e) = &s.error {
        out.push(Line::from(Span::styled(
            format!("Specs tidak tersedia: {e}"),
            Style::new().fg(Color::Yellow),
        )));
        return out;
    }
    let mut push = |name: &str, spans: Vec<Span<'static>>| {
        let mut v = vec![label(name)];
        v.extend(spans);
        out.push(Line::from(v));
    };
    if let Some(os) = &s.os {
        let mut t = os.clone();
        if let Some(a) = &s.arch {
            t.push_str(&format!(" · {a}"));
        }
        push("OS", vec![Span::raw(t)]);
    }
    if let Some(k) = &s.kernel {
        push("Kernel", vec![Span::raw(k.clone())]);
    }
    if s.cores.is_some() || s.cpu_model.is_some() {
        let mut parts = Vec::new();
        if let Some(c) = s.cores {
            parts.push(format!("{c} core"));
        }
        if let Some(m) = &s.cpu_model {
            parts.push(m.clone());
        }
        if let Some(v) = &s.virt {
            parts.push(v.clone());
        }
        push("CPU", vec![Span::raw(parts.join(" · "))]);
    }
    let usage = |used: u64, total: u64, suffix: &str| -> Vec<Span<'static>> {
        let (fill, empty, pct) = bar(used, total, 10);
        vec![
            Span::styled(fill, Style::new().fg(level_color(pct))),
            Span::styled(empty, dim),
            Span::raw(format!("  {} / {}  ", fmt_kb(used), fmt_kb(total))),
            Span::styled(format!("({pct}%){suffix}"), dim),
        ]
    };
    if let (Some(t), Some(a)) = (s.mem_total, s.mem_avail) {
        push("RAM", usage(t.saturating_sub(a), t, ""));
    }
    if let (Some(t), Some(u)) = (s.disk_total, s.disk_used) {
        push("Disk", usage(u, t, "  /"));
    }
    if let Some(u) = s.uptime {
        push("Uptime", vec![Span::raw(fmt_duration(u))]);
    }
    if let Some([a, b, c]) = s.load {
        let f = |x: f32| format!("{x:.2}").replace('.', ",");
        push(
            "Load",
            vec![Span::raw(format!("{}  {}  {}", f(a), f(b), f(c)))],
        );
    }
    if let Some(ip) = &s.ip {
        push("IP", vec![Span::raw(ip.clone())]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes_and_durations() {
        assert_eq!(fmt_kb(3982620), "3,8 GB");
        assert_eq!(fmt_kb(41152736), "39 GB");
        assert_eq!(fmt_kb(524288), "512 MB");
        assert_eq!(fmt_duration(1036800), "12 hari");
        assert_eq!(fmt_duration(7200), "2 jam");
        assert_eq!(fmt_ago(1000, 1030), "diambil baru saja");
        assert_eq!(fmt_ago(1000, 1000 + 300), "diambil 5 mnt lalu");
    }

    #[test]
    fn bar_fills_by_percent() {
        assert_eq!(bar(32, 100, 10), ("███".into(), "░░░░░░░".into(), 32));
        assert_eq!(bar(5, 0, 10).2, 0);
        assert_eq!(bar(200, 100, 10).2, 100);
        assert_eq!(level_color(95), Color::Red);
        assert_eq!(level_color(75), Color::Yellow);
        assert_eq!(level_color(10), Color::Green);
    }
}
