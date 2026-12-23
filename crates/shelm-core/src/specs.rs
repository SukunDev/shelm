//! Specs VPS per host: diambil lewat satu skrip `sh` baca-saja saat connect,
//! di-cache di `~/.local/state/shelm/specs.json` agar tetap tampil offline.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Skrip POSIX `sh` (tanpa kutip tunggal, karena dibungkus `sh -c '…'`).
/// Setiap baris keluaran berbentuk `kunci=nilai`; data yang tidak tersedia
/// dilewati.
pub const PROBE_SCRIPT: &str = r#"
if [ -r /etc/os-release ]; then . /etc/os-release; echo "os=$PRETTY_NAME"; else echo "os=$(uname -s)"; fi
echo "kernel=$(uname -r)"
echo "arch=$(uname -m)"
echo "hostname=$(hostname 2>/dev/null || uname -n)"
echo "cores=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null)"
[ -r /proc/cpuinfo ] && echo "cpu=$(grep -m1 -E "^(model name|Hardware|cpu model|Processor)" /proc/cpuinfo | cut -d: -f2-)"
command -v systemd-detect-virt >/dev/null 2>&1 && echo "virt=$(systemd-detect-virt 2>/dev/null)"
[ -r /proc/meminfo ] && echo "mem=$(grep -E "^(MemTotal|MemAvailable|SwapTotal|SwapFree):" /proc/meminfo | tr -s " " | tr "\n" ";")"
echo "disk=$(df -kP / 2>/dev/null | tail -n 1)"
[ -r /proc/uptime ] && echo "uptime=$(cut -d" " -f1 /proc/uptime)"
[ -r /proc/loadavg ] && echo "load=$(cut -d" " -f1-3 /proc/loadavg)"
ip=$(hostname -I 2>/dev/null | cut -d" " -f1)
[ -z "$ip" ] && ip=$(ip -4 route get 1.1.1.1 2>/dev/null | grep -o "src [0-9.]*" | cut -d" " -f2)
echo "ip=$ip"
"#;

/// Perintah lengkap untuk channel exec (shell login user bisa apa saja,
/// termasuk fish, jadi skrip selalu dijalankan oleh `sh`).
pub fn probe_command() -> String {
    format!("sh -c '{PROBE_SCRIPT}'")
}

/// Skrip ringan untuk monitoring live (M20): hanya nilai yang berubah.
/// Baris CPU dari `/proc/stat` memakai kunci `stat` (bukan `cpu`, yang di
/// [`PROBE_SCRIPT`] berarti model CPU). Server tanpa `/proc` menjawab
/// `unsupported=1`.
pub const LIVE_SCRIPT: &str = r#"
[ -r /proc/stat ] || { echo "unsupported=1"; exit 0; }
echo "stat=$(head -n 1 /proc/stat)"
[ -r /proc/meminfo ] && echo "mem=$(grep -E "^(MemTotal|MemAvailable|SwapTotal|SwapFree):" /proc/meminfo | tr -s " " | tr "\n" ";")"
echo "disk=$(df -kP / 2>/dev/null | tail -n 1)"
[ -r /proc/uptime ] && echo "uptime=$(cut -d" " -f1 /proc/uptime)"
[ -r /proc/loadavg ] && echo "load=$(cut -d" " -f1-3 /proc/loadavg)"
echo "stats=$(grep "^cpu[0-9]" /proc/stat | tr "\n" ";")"
df -kP -x tmpfs -x devtmpfs -x overlay -x squashfs -x efivarfs 2>/dev/null | tail -n +2 | while read -r f b u a c m; do echo "mount=$b $u $m"; done
[ -r /proc/net/dev ] && echo "net=$(tail -n +3 /proc/net/dev | tr -s " " | tr "\n" ";")"
p=$(ps -eo pid=,pcpu=,comm= --sort=-pcpu 2>/dev/null | head -n 5)
[ -n "$p" ] && echo "$p" | sed "s/^ */proc=/"
"#;

pub fn live_command() -> String {
    format!("sh -c '{LIVE_SCRIPT}'")
}

/// Penghitung waktu CPU kumulatif (jiffies) dari baris `cpu` `/proc/stat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTimes {
    pub total: u64,
    /// idle + iowait.
    pub idle: u64,
}

/// Satu filesystem dari `df` (M39), satuan kB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub path: String,
    pub total: u64,
    pub used: u64,
}

/// Satu proses teratas menurut CPU (M39).
#[derive(Debug, Clone, PartialEq)]
pub struct Proc {
    pub pid: u32,
    /// Persen CPU menurut `ps` (rata-rata sejak proses mulai, bisa > 100).
    pub cpu: f32,
    pub name: String,
}

/// Penghitung byte satu interface jaringan dari `/proc/net/dev` (M47/M51).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetDev {
    pub name: String,
    pub rx: u64,
    pub tx: u64,
}

/// Isi baris `net=`: `iface: rx_bytes … (8 kolom) tx_bytes …;` per interface.
/// Loopback dibuang.
fn parse_net(v: &str) -> Vec<NetDev> {
    v.split(';')
        .filter_map(|seg| {
            let (name, rest) = seg.split_once(':')?;
            let name = name.trim();
            let n: Vec<u64> = rest
                .split_whitespace()
                .filter_map(|x| x.parse().ok())
                .collect();
            (!name.is_empty() && name != "lo" && n.len() >= 9).then(|| NetDev {
                name: name.to_string(),
                rx: n[0],
                tx: n[8],
            })
        })
        .collect()
}

/// Satu sampel monitoring live.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveSample {
    pub cpu: Option<CpuTimes>,
    /// Penghitung per core (`cpu0`, `cpu1`, …), urut nomor core.
    pub cores: Vec<CpuTimes>,
    /// Filesystem nyata (tanpa tmpfs dan sejenisnya), urut seperti `df`.
    pub mounts: Vec<Mount>,
    /// Proses teratas menurut CPU, terbesar dulu (maks 5).
    pub procs: Vec<Proc>,
    /// Interface jaringan selain loopback (M47/M51).
    pub net: Vec<NetDev>,
    pub mem_total: Option<u64>,
    pub mem_avail: Option<u64>,
    pub swap_total: Option<u64>,
    pub swap_free: Option<u64>,
    pub disk_total: Option<u64>,
    pub disk_used: Option<u64>,
    pub uptime: Option<u64>,
    pub load: Option<[f32; 3]>,
    /// Server tanpa `/proc` (BSD, macOS): jangan di-poll lagi.
    pub unsupported: bool,
}

/// `cpu  user nice system idle iowait irq softirq steal ...` → total dan idle.
fn parse_stat(v: &str) -> Option<CpuTimes> {
    let mut it = v.split_whitespace();
    let name = it.next()?;
    if !name.starts_with("cpu") || !name[3..].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let f: Vec<u64> = it.take(8).filter_map(|x| x.parse().ok()).collect();
    if f.len() < 4 {
        return None;
    }
    Some(CpuTimes {
        total: f.iter().sum(),
        idle: f[3] + f.get(4).copied().unwrap_or(0),
    })
}

/// Parse keluaran [`LIVE_SCRIPT`].
pub fn parse_live(out: &str) -> LiveSample {
    // mem, disk, uptime, load memakai format yang sama dengan probe penuh.
    let p = parse_probe(out);
    let mut s = LiveSample {
        cpu: None,
        cores: Vec::new(),
        mounts: Vec::new(),
        procs: Vec::new(),
        net: Vec::new(),
        mem_total: p.mem_total,
        mem_avail: p.mem_avail,
        swap_total: p.swap_total,
        swap_free: p.swap_free,
        disk_total: p.disk_total,
        disk_used: p.disk_used,
        uptime: p.uptime,
        load: p.load,
        unsupported: false,
    };
    for line in out.lines() {
        match line.split_once('=') {
            Some(("stat", v)) => s.cpu = parse_stat(v),
            Some(("stats", v)) => {
                s.cores = v
                    .split(';')
                    .filter(|l| l.trim().as_bytes().get(3).is_some_and(u8::is_ascii_digit))
                    .filter_map(parse_stat)
                    .collect();
            }
            Some(("mount", v)) => {
                let mut it = v.splitn(3, ' ');
                if let (Some(Ok(total)), Some(Ok(used)), Some(path)) = (
                    it.next().map(str::parse),
                    it.next().map(str::parse),
                    it.next(),
                ) && !path.is_empty()
                    && total > 0
                    && !s.mounts.iter().any(|m| m.path == path)
                {
                    s.mounts.push(Mount {
                        path: path.to_string(),
                        total,
                        used,
                    });
                }
            }
            Some(("proc", v)) => {
                let mut it = v.split_whitespace();
                if let (Some(Ok(pid)), Some(Ok(cpu))) =
                    (it.next().map(str::parse), it.next().map(str::parse))
                {
                    let name = it.collect::<Vec<_>>().join(" ");
                    if !name.is_empty() {
                        s.procs.push(Proc { pid, cpu, name });
                    }
                }
            }
            Some(("net", v)) => s.net = parse_net(v),
            Some(("unsupported", _)) => s.unsupported = true,
            _ => {}
        }
    }
    // `ps` tanpa `--sort` (mis. BusyBox) tidak menghasilkan apa-apa, tetapi
    // urutkan tetap agar tidak bergantung pada server.
    s.procs.sort_by(|a, b| {
        b.cpu
            .partial_cmp(&a.cpu)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    s.procs.truncate(5);
    s
}

/// Pemakaian CPU (0–100) di antara dua sampel. `None` bila tidak ada selisih
/// atau penghitung mundur (server reboot).
pub fn cpu_pct(prev: CpuTimes, cur: CpuTimes) -> Option<f32> {
    let total = cur.total.checked_sub(prev.total)?;
    let idle = cur.idle.checked_sub(prev.idle)?;
    if total == 0 {
        return None;
    }
    Some((total.saturating_sub(idle) as f32 * 100.0 / total as f32).clamp(0.0, 100.0))
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostSpecs {
    /// Waktu pengambilan (detik sejak UNIX epoch).
    pub fetched_at: u64,
    pub os: Option<String>,
    pub kernel: Option<String>,
    pub arch: Option<String>,
    pub hostname: Option<String>,
    pub cpu_model: Option<String>,
    pub cores: Option<u32>,
    pub virt: Option<String>,
    /// Satuan kB.
    pub mem_total: Option<u64>,
    pub mem_avail: Option<u64>,
    pub swap_total: Option<u64>,
    pub swap_free: Option<u64>,
    /// Disk `/`, satuan kB.
    pub disk_total: Option<u64>,
    pub disk_used: Option<u64>,
    /// Detik.
    pub uptime: Option<u64>,
    pub load: Option<[f32; 3]>,
    pub ip: Option<String>,
    /// Alasan bila specs tidak bisa diambil.
    pub error: Option<String>,
}

fn nonempty(v: &str) -> Option<String> {
    let v = v.trim().trim_matches('"').trim();
    (!v.is_empty()).then(|| v.to_string())
}

impl HostSpecs {
    /// Perbarui nilai yang berubah dari sampel live; nilai statis (OS, CPU,
    /// kernel) tidak disentuh.
    pub fn apply_live(&mut self, l: &LiveSample) {
        let set = |dst: &mut Option<u64>, v: Option<u64>| {
            if v.is_some() {
                *dst = v;
            }
        };
        set(&mut self.mem_total, l.mem_total);
        set(&mut self.mem_avail, l.mem_avail);
        set(&mut self.swap_total, l.swap_total);
        set(&mut self.swap_free, l.swap_free);
        set(&mut self.disk_total, l.disk_total);
        set(&mut self.disk_used, l.disk_used);
        set(&mut self.uptime, l.uptime);
        if l.load.is_some() {
            self.load = l.load;
        }
    }
}

/// Parse keluaran [`PROBE_SCRIPT`].
pub fn parse_probe(out: &str) -> HostSpecs {
    let mut s = HostSpecs::default();
    for line in out.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "os" => s.os = nonempty(v),
            "kernel" => s.kernel = nonempty(v),
            "arch" => s.arch = nonempty(v),
            "hostname" => s.hostname = nonempty(v),
            "cores" => s.cores = v.trim().parse().ok(),
            "cpu" => s.cpu_model = nonempty(&v.split_whitespace().collect::<Vec<_>>().join(" ")),
            "virt" => s.virt = nonempty(v).filter(|v| v != "none"),
            "mem" => {
                for item in v.split(';') {
                    let mut it = item.split_whitespace();
                    let (Some(name), Some(n)) = (it.next(), it.next()) else {
                        continue;
                    };
                    let n: Option<u64> = n.parse().ok();
                    match name.trim_end_matches(':') {
                        "MemTotal" => s.mem_total = n,
                        "MemAvailable" => s.mem_avail = n,
                        "SwapTotal" => s.swap_total = n,
                        "SwapFree" => s.swap_free = n,
                        _ => {}
                    }
                }
            }
            "disk" => {
                // fs 1024-blocks used available capacity mount
                let f: Vec<&str> = v.split_whitespace().collect();
                if f.len() >= 4 {
                    s.disk_total = f[1].parse().ok();
                    s.disk_used = f[2].parse().ok();
                }
            }
            "uptime" => {
                s.uptime = v
                    .split_whitespace()
                    .next()
                    .and_then(|u| u.parse::<f64>().ok())
                    .map(|u| u as u64)
            }
            "load" => {
                let l: Vec<f32> = v
                    .split_whitespace()
                    .filter_map(|x| x.parse().ok())
                    .collect();
                if l.len() == 3 {
                    s.load = Some([l[0], l[1], l[2]]);
                }
            }
            "ip" => s.ip = nonempty(v),
            _ => {}
        }
    }
    s
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpecsFile {
    #[serde(default)]
    pub hosts: BTreeMap<String, HostSpecs>,
}

impl SpecsFile {
    /// File yang tidak ada atau rusak menghasilkan cache kosong.
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let body = serde_json::to_vec_pretty(self)?;
        crate::persist::write_private_atomic(path, &[&body]).context("failed to save specs.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_has_no_single_quotes() {
        assert!(!PROBE_SCRIPT.contains('\''));
        assert!(probe_command().starts_with("sh -c '"));
        assert!(!LIVE_SCRIPT.contains('\''));
        assert!(live_command().starts_with("sh -c '"));
    }

    #[test]
    fn parses_live_sample_and_cpu_usage() {
        let a = parse_live(
            "stat=cpu  100 0 50 800 50 0 0 0 0 0\n\
             mem=MemTotal: 2000 kB;MemAvailable: 500 kB;SwapTotal: 0 kB;SwapFree: 0 kB;\n\
             disk=/dev/vda1 1000 600 400 60% /\nuptime=3600.5 10.0\nload=1.50 0.75 0.25\n",
        );
        assert_eq!(
            a.cpu,
            Some(CpuTimes {
                total: 1000,
                idle: 850
            })
        );
        assert_eq!((a.mem_total, a.mem_avail), (Some(2000), Some(500)));
        assert_eq!((a.disk_total, a.disk_used), (Some(1000), Some(600)));
        assert_eq!(a.uptime, Some(3600));
        assert_eq!(a.load, Some([1.5, 0.75, 0.25]));
        assert!(!a.unsupported);
        // 1000 jiffies berikutnya: 250 sibuk → 25%.
        let b = parse_live("stat=cpu  200 0 200 1450 150 0 0 0 0 0\n");
        assert_eq!(cpu_pct(a.cpu.unwrap(), b.cpu.unwrap()), Some(25.0));
        // Tanpa selisih, atau penghitung mundur (reboot): tidak ada angka.
        assert_eq!(cpu_pct(a.cpu.unwrap(), a.cpu.unwrap()), None);
        assert_eq!(cpu_pct(b.cpu.unwrap(), a.cpu.unwrap()), None);
        // Baris rusak dan server tanpa /proc.
        assert_eq!(parse_live("stat=intr 1 2 3\n").cpu, None);
        assert!(parse_live("unsupported=1\n").unsupported);
    }

    #[test]
    fn parses_cores_mounts_and_procs() {
        let s = parse_live(
            "stats=cpu0 10 0 10 80 0 0 0 0;cpu1 50 0 0 50 0 0 0 0;cpu 1 2 3 4;\n\
             mount=1000 400 /\nmount=5000 4500 /mnt/my data\nmount=0 0 /zero\nmount=x 1 /bad\n\
             proc=12 3.5 nginx\nproc=7 40.0 php-fpm: pool www\nproc=x 1 bad\n",
        );
        assert_eq!(s.cores.len(), 2, "baris `cpu` total tidak ikut");
        assert_eq!(
            s.cores[1],
            CpuTimes {
                total: 100,
                idle: 50
            }
        );
        assert_eq!(
            s.mounts,
            [
                Mount {
                    path: "/".into(),
                    total: 1000,
                    used: 400
                },
                Mount {
                    path: "/mnt/my data".into(),
                    total: 5000,
                    used: 4500
                },
            ]
        );
        assert_eq!(s.procs.len(), 2);
        assert_eq!(s.procs[0].name, "php-fpm: pool www", "urut CPU terbesar");
        assert_eq!(
            s.procs[1],
            Proc {
                pid: 12,
                cpu: 3.5,
                name: "nginx".into()
            }
        );
    }

    #[test]
    fn apply_live_keeps_static_fields() {
        let mut s = HostSpecs {
            os: Some("Debian 12".into()),
            cpu_model: Some("EPYC".into()),
            mem_total: Some(2000),
            mem_avail: Some(1500),
            load: Some([0.1, 0.1, 0.1]),
            ..Default::default()
        };
        s.apply_live(&LiveSample {
            mem_avail: Some(400),
            load: Some([2.0, 1.0, 0.5]),
            ..Default::default()
        });
        assert_eq!(s.os.as_deref(), Some("Debian 12"));
        assert_eq!(s.cpu_model.as_deref(), Some("EPYC"));
        assert_eq!((s.mem_total, s.mem_avail), (Some(2000), Some(400)));
        assert_eq!(s.load, Some([2.0, 1.0, 0.5]));
    }

    #[test]
    fn parses_linux_output() {
        let out = "os=Ubuntu 24.04.1 LTS\nkernel=6.8.0-49-generic\narch=x86_64\nhostname=web1\n\
cores=4\ncpu= AMD EPYC 7543   32-Core Processor\nvirt=kvm\n\
mem=MemTotal: 3982620 kB;MemAvailable: 2712000 kB;SwapTotal: 0 kB;SwapFree: 0 kB;\n\
disk=/dev/vda1 41152736 24600000 16536352 60% /\nuptime=1036800.55 4000000.1\n\
load=0.42 0.35 0.30\nip=10.0.1.10\n";
        let s = parse_probe(out);
        assert_eq!(s.os.as_deref(), Some("Ubuntu 24.04.1 LTS"));
        assert_eq!(
            s.cpu_model.as_deref(),
            Some("AMD EPYC 7543 32-Core Processor")
        );
        assert_eq!(s.cores, Some(4));
        assert_eq!(s.virt.as_deref(), Some("kvm"));
        assert_eq!(s.mem_total, Some(3982620));
        assert_eq!(s.mem_avail, Some(2712000));
        assert_eq!(s.swap_total, Some(0));
        assert_eq!(s.disk_total, Some(41152736));
        assert_eq!(s.disk_used, Some(24600000));
        assert_eq!(s.uptime, Some(1036800));
        assert_eq!(s.load, Some([0.42, 0.35, 0.30]));
        assert_eq!(s.ip.as_deref(), Some("10.0.1.10"));
    }

    #[test]
    fn non_linux_and_garbage_are_partial() {
        let s = parse_probe(
            "os=FreeBSD\nkernel=14.1-RELEASE\narch=amd64\nvirt=none\nip=\nnoise\nload=x y\n",
        );
        assert_eq!(s.os.as_deref(), Some("FreeBSD"));
        assert_eq!(s.virt, None);
        assert_eq!(s.ip, None);
        assert_eq!(s.load, None);
        assert_eq!(s.mem_total, None);
    }

    #[test]
    fn file_roundtrip_and_corrupt_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("specs.json");
        assert!(SpecsFile::load(&p).hosts.is_empty());
        let mut f = SpecsFile::default();
        f.hosts
            .insert("web".into(), parse_probe("os=Debian\ncores=2\n"));
        f.save(&p).unwrap();
        assert_eq!(SpecsFile::load(&p).hosts["web"].cores, Some(2));
        std::fs::write(&p, "{bukan json").unwrap();
        assert!(SpecsFile::load(&p).hosts.is_empty());
    }

    #[test]
    fn parses_net_dev() {
        let out = "net= lo: 100 1 0 0 0 0 0 0 100 1 0 0 0 0 0 0; eth0: 5000 10 0 0 0 0 0 0 7000 9 0 0 0 0 0 0; wg0:12 1 0 0 0 0 0 0 34 1 0 0 0 0 0 0;rusak;\n";
        let s = parse_live(out);
        assert_eq!(
            s.net,
            [
                NetDev {
                    name: "eth0".into(),
                    rx: 5000,
                    tx: 7000
                },
                NetDev {
                    name: "wg0".into(),
                    rx: 12,
                    tx: 34
                },
            ]
        );
        assert!(LIVE_SCRIPT.contains("/proc/net/dev") && !LIVE_SCRIPT.contains('\''));
    }
}
