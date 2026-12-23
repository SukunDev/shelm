//! Specs VPS: probe di background setiap koneksi baru (dibatasi per host),
//! cache ke `specs.json`, dan baris-baris bagian "Server" di detail host.

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use std::collections::{HashMap, VecDeque};

use shelm_core::HostSpecs;
use shelm_core::specs::{
    CpuTimes, LiveSample, Mount, Proc, cpu_pct, live_command, parse_live, parse_probe,
    probe_command,
};
use shelm_ssh::Connection;
use tracing::debug;

use crate::app::App;
use crate::session::AppEvent;

/// Interval monitoring live (M20).
pub(crate) const LIVE_INTERVAL: Duration = Duration::from_secs(5);
const LIVE_TIMEOUT: Duration = Duration::from_secs(4);
/// Sampel live dianggap masih segar selama ini.
const LIVE_FRESH: Duration = Duration::from_secs(15);
/// Titik riwayat CPU untuk sparkline.
pub(crate) const HISTORY: usize = 30;
/// Interval monitoring saat tab sesi yang tampil (M39): lebih jarang, tapi
/// riwayat tidak terputus.
const LIVE_INTERVAL_BACKGROUND: Duration = Duration::from_secs(15);

/// Status monitoring live satu host, hanya di memori.
#[derive(Debug, Default)]
pub(crate) struct LiveState {
    last_cpu: Option<CpuTimes>,
    pub cpu_pct: Option<f32>,
    /// Riwayat CPU %, terlama di depan.
    pub history: VecDeque<f32>,
    /// Riwayat RAM terpakai %, terlama di depan (M39).
    pub mem_history: VecDeque<f32>,
    last_cores: Vec<CpuTimes>,
    /// CPU % per core (M39).
    pub core_pct: Vec<f32>,
    /// Filesystem nyata dan proses teratas dari sampel terakhir (M39).
    pub mounts: Vec<Mount>,
    pub procs: Vec<Proc>,
    /// Laju jaringan (byte/detik, terima & kirim) dan interface yang aktif
    /// (M47/M51).
    pub net_rate: Option<(f64, f64)>,
    pub net_ifaces: Vec<String>,
    last_net: Option<(u64, u64, tokio::time::Instant)>,
    updated: Option<tokio::time::Instant>,
    /// Waktu exec live terakhir dimulai.
    polled: Option<tokio::time::Instant>,
    /// Server tanpa `/proc`: tidak di-poll lagi.
    unsupported: bool,
}

impl LiveState {
    /// Catat sampel; CPU % dihitung dari selisih dengan sampel sebelumnya.
    fn record(&mut self, s: &LiveSample, now: tokio::time::Instant) {
        let push = |h: &mut VecDeque<f32>, v: f32| {
            if h.len() == HISTORY {
                h.pop_front();
            }
            h.push_back(v);
        };
        if let Some(cur) = s.cpu {
            if let Some(prev) = self.last_cpu {
                self.cpu_pct = cpu_pct(prev, cur);
                if let Some(p) = self.cpu_pct {
                    push(&mut self.history, p);
                }
            }
            self.last_cpu = Some(cur);
        }
        if !s.cores.is_empty() {
            if self.last_cores.len() == s.cores.len() {
                self.core_pct = self
                    .last_cores
                    .iter()
                    .zip(&s.cores)
                    .map(|(a, b)| cpu_pct(*a, *b).unwrap_or(0.0))
                    .collect();
            }
            self.last_cores = s.cores.clone();
        }
        if let (Some(t), Some(a)) = (s.mem_total, s.mem_avail)
            && t > 0
        {
            push(
                &mut self.mem_history,
                t.saturating_sub(a) as f32 * 100.0 / t as f32,
            );
        }
        self.mounts = s.mounts.clone();
        self.procs = s.procs.clone();
        if !s.net.is_empty() {
            let rx: u64 = s.net.iter().map(|n| n.rx).sum();
            let tx: u64 = s.net.iter().map(|n| n.tx).sum();
            if let Some((prx, ptx, at)) = self.last_net {
                let secs = now.duration_since(at).as_secs_f64();
                // Penghitung mundur (interface dibuat ulang): lewati sampel ini.
                if secs > 0.5 && rx >= prx && tx >= ptx {
                    self.net_rate = Some(((rx - prx) as f64 / secs, (tx - ptx) as f64 / secs));
                }
            }
            self.last_net = Some((rx, tx, now));
            self.net_ifaces = s
                .net
                .iter()
                .filter(|n| n.rx + n.tx > 0)
                .map(|n| n.name.clone())
                .collect();
        }
        self.updated = Some(now);
    }

    pub fn fresh(&self) -> bool {
        // Saat tab sesi tampil, sampel datang lebih jarang.
        self.updated
            .is_some_and(|t| t.elapsed() < LIVE_FRESH + LIVE_INTERVAL_BACKGROUND)
    }
}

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

    /// Host yang punya pane terminal/SFTP tersambung, satu koneksi per host.
    fn live_conns(&self) -> HashMap<String, Arc<Connection>> {
        let mut out = HashMap::new();
        for p in self.tabs.iter().flat_map(|t| &t.panes) {
            if let Some(c) = p.state.conn().filter(|c| !c.is_closed()) {
                out.entry(p.source.id().to_string())
                    .or_insert_with(|| c.clone());
            }
        }
        // Forward sengaja tidak dihitung: tanpa pane terbuka, kartu host
        // menunjukkan "tidak ada sesi", jadi angka live akan membingungkan.
        out
    }

    /// Tick monitoring live: satu exec ringan per host yang tersambung, tiap
    /// 5 detik saat daftar host tampil dan tiap 15 detik saat tab sesi yang
    /// tampil, agar riwayat tidak terputus.
    pub(crate) fn live_tick(&mut self) {
        let conns = self.live_conns();
        // Host yang sudah tidak tersambung kembali ke tampilan cache.
        self.live.retain(|h, _| conns.contains_key(h));
        let background = self.view != crate::app::View::Hosts;
        let now = tokio::time::Instant::now();
        for (host, conn) in conns {
            let state = self.live.entry(host.clone()).or_default();
            let recent = state
                .polled
                .is_some_and(|t| now.duration_since(t) < LIVE_INTERVAL_BACKGROUND);
            if state.unsupported || (background && recent) {
                continue;
            }
            if !self.live_inflight.insert(host.clone()) {
                continue;
            }
            state.polled = Some(now);
            let tx = self.tx.clone();
            tokio::spawn(async move {
                let out = Arc::new(Mutex::new(Vec::new()));
                let res = tokio::time::timeout(
                    LIVE_TIMEOUT,
                    shelm_ssh::exec::exec(&conn, &live_command(), out.clone()),
                )
                .await;
                // Arc hanya dipegang selama exec (penutupan berbasis strong_count).
                drop(conn);
                let res = match res {
                    Err(_) => Err("timed out".to_string()),
                    Ok(Err(e)) => Err(format!("{e:#}")),
                    Ok(Ok(_)) => {
                        let text = out
                            .lock()
                            .map(|o| String::from_utf8_lossy(&o).into_owned())
                            .unwrap_or_default();
                        Ok(parse_live(&text))
                    }
                };
                let _ = tx.send(AppEvent::Live(host, res)).await;
            });
        }
    }

    pub(crate) fn on_live(&mut self, host: String, res: Result<LiveSample, String>) {
        self.live_inflight.remove(&host);
        let sample = match res {
            Ok(s) => s,
            Err(e) => {
                // Sampel berikutnya dicoba lagi; tampilan menjadi basi sendiri.
                debug!(host, error = %e, "sampel live gagal");
                return;
            }
        };
        let state = self.live.entry(host.clone()).or_default();
        if sample.unsupported {
            state.unsupported = true;
            return;
        }
        state.record(&sample, tokio::time::Instant::now());
        // RAM dari sampel ini saja (bukan riwayat), agar menit tanpa data
        // RAM tidak diisi angka lama.
        let mem = match (sample.mem_total, sample.mem_avail) {
            (Some(t), Some(a)) if t > 0 => Some(t.saturating_sub(a) as f32 * 100.0 / t as f32),
            _ => None,
        };
        let cpu = state.cpu_pct.filter(|_| sample.cpu.is_some());
        self.metrics_add(&host, cpu, mem);
        // Hanya di memori: specs.json ditulis oleh probe penuh saat connect.
        if self.file.hosts.contains_key(&host) {
            let s = self.specs.hosts.entry(host).or_default();
            s.apply_live(&sample);
            // Angka sudah baru: setelah putus, label "fetched …" tetap jujur.
            s.fetched_at = now_secs();
        }
    }

    /// Status live yang masih segar untuk host ini.
    pub(crate) fn live_for(&self, host: &str) -> Option<&LiveState> {
        self.live.get(host).filter(|l| l.fresh() && !l.unsupported)
    }

    pub(crate) fn forget_specs(&mut self, host: &str) {
        if self.recent.hosts.remove(host).is_some() {
            let _ = self.recent.save(&self.paths.recent_file());
        }
        if self.specs.hosts.remove(host).is_some() {
            let _ = self.specs.save(&self.paths.specs_file());
        }
        shelm_core::metrics::remove(&self.paths.metrics_dir(), host);
        self.metrics_acc.remove(host);
    }
}

/// Rata-rata satu menit yang sedang dikumpulkan per host (M47).
#[derive(Debug, Default)]
pub(crate) struct MinuteAcc {
    minute: u32,
    cpu: (f32, u32),
    mem: (f32, u32),
}

impl MinuteAcc {
    fn point(&self) -> shelm_core::metrics::Point {
        let avg = |(s, n): (f32, u32)| (n > 0).then(|| s / n as f32);
        shelm_core::metrics::Point {
            minute: self.minute,
            cpu: avg(self.cpu),
            mem: avg(self.mem),
        }
    }
}

pub(crate) fn now_minute() -> u32 {
    (now_secs() / 60) as u32
}

impl App {
    /// Tambahkan sampel ke rata-rata menit berjalan; menit sebelumnya
    /// ditulis ke disk saat menit berganti.
    pub(crate) fn metrics_add(&mut self, host: &str, cpu: Option<f32>, mem: Option<f32>) {
        if !self.file.hosts.contains_key(host) || (cpu.is_none() && mem.is_none()) {
            return;
        }
        let minute = now_minute();
        let acc = self.metrics_acc.entry(host.to_string()).or_default();
        if acc.minute != minute {
            let done = std::mem::replace(
                acc,
                MinuteAcc {
                    minute,
                    ..Default::default()
                },
            );
            if done.minute != 0 {
                self.metrics_write(host, &done);
            }
        }
        let acc = self.metrics_acc.entry(host.to_string()).or_default();
        if let Some(c) = cpu {
            acc.cpu.0 += c;
            acc.cpu.1 += 1;
        }
        if let Some(m) = mem {
            acc.mem.0 += m;
            acc.mem.1 += 1;
        }
    }

    fn metrics_write(&self, host: &str, acc: &MinuteAcc) {
        let p = acc.point();
        if p.cpu.is_none() && p.mem.is_none() {
            return;
        }
        if let Err(e) = shelm_core::metrics::record(&self.paths.metrics_dir(), host, p) {
            debug!(host, error = %e, "gagal menulis riwayat monitoring");
        }
        self.metrics_view.borrow_mut().remove(host);
    }

    /// Saat keluar: tulis menit yang belum selesai.
    pub(crate) fn metrics_flush_all(&mut self) {
        let accs = std::mem::take(&mut self.metrics_acc);
        for (host, acc) in &accs {
            self.metrics_write(host, acc);
        }
    }

    /// Saat start: buang file host yang sudah tidak ada di hosts.toml.
    pub(crate) fn metrics_prune(&self) {
        let keep = self.file.hosts.keys().cloned().collect();
        let n = shelm_core::metrics::prune(&self.paths.metrics_dir(), &keep);
        if n > 0 {
            tracing::info!(dibuang = n, "riwayat monitoring host yang dihapus");
        }
    }

    /// Titik 24 jam terakhir host (file dibaca ulang paling sering sekali
    /// per menit), termasuk menit yang sedang berjalan.
    pub(crate) fn metrics_points(&self, host: &str) -> Vec<shelm_core::metrics::Point> {
        let now = now_minute();
        let mut cache = self.metrics_view.borrow_mut();
        let entry = cache.entry(host.to_string()).or_insert((0, Vec::new()));
        if entry.0 != now {
            *entry = (
                now,
                shelm_core::metrics::load(&self.paths.metrics_dir(), host, now),
            );
        }
        let mut pts = entry.1.clone();
        if let Some(acc) = self.metrics_acc.get(host).filter(|a| a.minute == now) {
            pts.retain(|p| p.minute != now);
            pts.push(acc.point());
        }
        pts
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
/// Grafik kecil riwayat CPU (`▁▂▃▅▇`), `width` titik terakhir.
pub(crate) fn sparkline(history: &VecDeque<f32>, width: usize) -> String {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let skip = history.len().saturating_sub(width);
    history
        .iter()
        .skip(skip)
        .map(|&p| BLOCKS[((p.clamp(0.0, 100.0) / 100.0 * 7.0).round()) as usize])
        .collect()
}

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
    fn live_state_cpu_history() {
        let mut l = LiveState::default();
        let now = tokio::time::Instant::now();
        let sample = |total, idle| LiveSample {
            cpu: Some(CpuTimes { total, idle }),
            ..Default::default()
        };
        l.record(&sample(1000, 900), now);
        assert_eq!(l.cpu_pct, None, "sampel pertama belum punya selisih");
        assert!(l.fresh());
        l.record(&sample(2000, 1400), now);
        assert_eq!(l.cpu_pct, Some(50.0));
        for i in 0..40 {
            l.record(&sample(3000 + i * 100, 1400 + i * 100), now);
        }
        assert_eq!(l.history.len(), HISTORY);
        assert_eq!(sparkline(&l.history, 4), "▁▁▁▁");
        let h: VecDeque<f32> = [0.0, 50.0, 100.0].into();
        assert_eq!(sparkline(&h, 10), "▁▅█");
        assert_eq!(sparkline(&h, 2), "▅█");
    }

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
