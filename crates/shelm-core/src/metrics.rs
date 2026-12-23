//! Riwayat monitoring di disk (M47): rata-rata CPU dan RAM per menit, 24 jam
//! terakhir per host.
//!
//! Satu file per host di `~/.local/state/shelm/metrics/<host>.bin`, berukuran
//! **tetap** ([`FILE_SIZE`] byte): header 8 byte + [`SLOTS`] slot × 8 byte.
//! Slot untuk menit `m` ada di indeks `m % SLOTS`, jadi menulis satu menit
//! hanya menimpa 8 byte dan file tidak pernah tumbuh. Slot berisi nomor menit
//! (sejak epoch), CPU %, dan RAM % (× 100). Slot yang menitnya lebih tua dari
//! 24 jam dianggap kosong.
//!
//! Total penyimpanan = [`FILE_SIZE`] × jumlah host yang pernah dimonitor;
//! file host yang sudah dihapus dibuang ([`prune`]).

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Jumlah slot: satu per menit selama 24 jam.
pub const SLOTS: usize = 24 * 60;
const SLOT: usize = 8;
const HEADER: &[u8; 8] = b"SHLMMET1";
/// Ukuran tetap satu file host.
pub const FILE_SIZE: u64 = (HEADER.len() + SLOTS * SLOT) as u64;

/// Rata-rata satu menit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Menit sejak epoch.
    pub minute: u32,
    /// CPU % (0–100); `None` bila menit itu tidak punya sampel CPU.
    pub cpu: Option<f32>,
    pub mem: Option<f32>,
}

/// Nilai "tidak ada" di slot.
const NONE: u16 = u16::MAX;

fn enc(v: Option<f32>) -> u16 {
    v.map(|p| (p.clamp(0.0, 100.0) * 100.0).round() as u16)
        .unwrap_or(NONE)
}

fn dec(v: u16) -> Option<f32> {
    (v != NONE).then(|| f32::from(v) / 100.0)
}

/// Nama file aman dari id host (`[A-Za-z0-9_-]`, lainnya `_`).
fn file_name(host: &str) -> String {
    let s: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{s}.bin")
}

pub fn path_for(dir: &Path, host: &str) -> PathBuf {
    dir.join(file_name(host))
}

/// Buka (atau buat, ukuran penuh, 0600) file host.
fn open(dir: &Path, host: &str) -> Result<std::fs::File> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .ok();
    let path = path_for(dir, host);
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("failed to open {}", path.display()))?;
    let mut head = [0u8; 8];
    let ok = f.read_exact(&mut head).is_ok() && &head == HEADER;
    if !ok || f.metadata()?.len() != FILE_SIZE {
        // File baru atau rusak: isi ulang (slot kosong = menit 0).
        f.set_len(0)?;
        f.seek(SeekFrom::Start(0))?;
        f.write_all(HEADER)?;
        f.write_all(&vec![0u8; SLOTS * SLOT])?;
    }
    Ok(f)
}

/// Tulis rata-rata satu menit untuk `host`.
pub fn record(dir: &Path, host: &str, p: Point) -> Result<()> {
    let mut f = open(dir, host)?;
    let idx = p.minute as usize % SLOTS;
    let mut slot = [0u8; SLOT];
    slot[..4].copy_from_slice(&p.minute.to_le_bytes());
    slot[4..6].copy_from_slice(&enc(p.cpu).to_le_bytes());
    slot[6..8].copy_from_slice(&enc(p.mem).to_le_bytes());
    f.seek(SeekFrom::Start((HEADER.len() + idx * SLOT) as u64))?;
    f.write_all(&slot)?;
    Ok(())
}

/// Titik 24 jam terakhir sampai menit `now` (inklusif), urut waktu.
pub fn load(dir: &Path, host: &str, now: u32) -> Vec<Point> {
    let Ok(bytes) = std::fs::read(path_for(dir, host)) else {
        return Vec::new();
    };
    if bytes.len() as u64 != FILE_SIZE || &bytes[..8] != HEADER {
        return Vec::new();
    }
    let oldest = now.saturating_sub(SLOTS as u32 - 1);
    let mut out: Vec<Point> = bytes[8..]
        .as_chunks::<SLOT>()
        .0
        .iter()
        .filter_map(|s| {
            let minute = u32::from_le_bytes(s[..4].try_into().ok()?);
            let cpu = dec(u16::from_le_bytes(s[4..6].try_into().ok()?));
            let mem = dec(u16::from_le_bytes(s[6..8].try_into().ok()?));
            (minute != 0 && minute >= oldest && minute <= now && (cpu.is_some() || mem.is_some()))
                .then_some(Point { minute, cpu, mem })
        })
        .collect();
    out.sort_by_key(|p| p.minute);
    out
}

/// Hapus file host.
pub fn remove(dir: &Path, host: &str) {
    let _ = std::fs::remove_file(path_for(dir, host));
}

/// Buang file host yang tidak ada di `keep`; mengembalikan jumlahnya.
pub fn prune(dir: &Path, keep: &HashSet<String>) -> usize {
    let wanted: HashSet<String> = keep.iter().map(|h| file_name(h)).collect();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.ends_with(".bin")
            && !wanted.contains(&name)
            && std::fs::remove_file(e.path()).is_ok()
        {
            n += 1;
        }
    }
    n
}

/// Ringkasan satu jendela waktu untuk tampilan: `buckets` kolom (rata-rata
/// per kolom, `None` = tanpa data) dan nilai maksimum.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Summary {
    pub cpu: Vec<Option<f32>>,
    pub mem: Vec<Option<f32>>,
    pub cpu_max: Option<f32>,
    pub mem_max: Option<f32>,
}

/// Bagi `minutes` menit terakhir (sampai `now`) ke `buckets` kolom.
pub fn summarize(points: &[Point], now: u32, minutes: u32, buckets: usize) -> Summary {
    let buckets = buckets.max(1);
    let start = now.saturating_sub(minutes - 1);
    let mut cpu = vec![(0.0f32, 0u32); buckets];
    let mut mem = vec![(0.0f32, 0u32); buckets];
    let mut s = Summary::default();
    for p in points
        .iter()
        .filter(|p| p.minute >= start && p.minute <= now)
    {
        let b = ((p.minute - start) as usize * buckets / minutes as usize).min(buckets - 1);
        if let Some(c) = p.cpu {
            cpu[b].0 += c;
            cpu[b].1 += 1;
            s.cpu_max = Some(s.cpu_max.map_or(c, |m: f32| m.max(c)));
        }
        if let Some(m) = p.mem {
            mem[b].0 += m;
            mem[b].1 += 1;
            s.mem_max = Some(s.mem_max.map_or(m, |x: f32| x.max(m)));
        }
    }
    let avg = |v: Vec<(f32, u32)>| -> Vec<Option<f32>> {
        v.into_iter()
            .map(|(sum, n)| (n > 0).then(|| sum / n as f32))
            .collect()
    };
    s.cpu = avg(cpu);
    s.mem = avg(mem);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(minute: u32, cpu: f32, mem: f32) -> Point {
        Point {
            minute,
            cpu: Some(cpu),
            mem: Some(mem),
        }
    }

    #[test]
    fn ring_file_has_fixed_size_and_wraps() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("metrics");
        let base = 29_000_000u32;
        // Tiga hari penuh: file tetap satu ukuran, hanya 24 jam terakhir terbaca.
        for m in 0..(3 * SLOTS as u32) {
            record(&dir, "web", pt(base + m, (m % 100) as f32, 50.0)).unwrap();
        }
        let path = path_for(&dir, "web");
        assert_eq!(std::fs::metadata(&path).unwrap().len(), FILE_SIZE);
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let now = base + 3 * SLOTS as u32 - 1;
        let pts = load(&dir, "web", now);
        assert_eq!(pts.len(), SLOTS);
        assert_eq!(pts.first().unwrap().minute, now - SLOTS as u32 + 1);
        assert_eq!(pts.last().unwrap().minute, now);
        // Sehari kemudian tanpa data: semua dianggap kosong.
        assert!(load(&dir, "web", now + SLOTS as u32).is_empty());
    }

    #[test]
    fn values_round_trip_and_none() {
        let d = tempfile::tempdir().unwrap();
        record(
            d.path(),
            "a/b",
            Point {
                minute: 10,
                cpu: Some(12.34),
                mem: None,
            },
        )
        .unwrap();
        let p = load(d.path(), "a/b", 10);
        assert_eq!(p.len(), 1);
        assert!((p[0].cpu.unwrap() - 12.34).abs() < 0.01);
        assert_eq!(p[0].mem, None);
        assert!(path_for(d.path(), "a/b").ends_with("a_b.bin"));
    }

    #[test]
    fn corrupt_file_is_reset_and_prune_removes_unknown_hosts() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(path_for(d.path(), "web"), b"rusak").unwrap();
        assert!(load(d.path(), "web", 100).is_empty());
        record(d.path(), "web", pt(100, 1.0, 2.0)).unwrap();
        assert_eq!(load(d.path(), "web", 100).len(), 1);
        record(d.path(), "old", pt(100, 1.0, 2.0)).unwrap();
        let keep: HashSet<String> = ["web".to_string()].into();
        assert_eq!(prune(d.path(), &keep), 1);
        assert!(!path_for(d.path(), "old").exists());
        assert!(path_for(d.path(), "web").exists());
    }

    #[test]
    fn summarize_buckets_and_max() {
        let now = 1000;
        let pts = vec![
            pt(941, 10.0, 40.0),
            pt(942, 30.0, 60.0),
            pt(999, 90.0, 50.0),
            pt(1000, 70.0, 50.0),
        ];
        let s = summarize(&pts, now, 60, 6);
        assert_eq!(s.cpu.len(), 6);
        assert_eq!(s.cpu[0], Some(20.0));
        assert_eq!(s.cpu[1], None);
        assert_eq!(s.cpu[5], Some(80.0));
        assert_eq!((s.cpu_max, s.mem_max), (Some(90.0), Some(60.0)));
        assert_eq!(summarize(&[], now, 60, 6).cpu_max, None);
    }
}
