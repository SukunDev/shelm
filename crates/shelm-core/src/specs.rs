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
}
