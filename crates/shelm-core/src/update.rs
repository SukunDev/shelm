//! Logika update tanpa jaringan (M22): versi, data rilis GitHub, pilihan
//! file sesuai cara pemasangan, `SHA256SUMS`, dan cache pengecekan.

use std::cmp::Ordering;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Pengecekan otomatis paling sering sekali per interval ini.
pub const CHECK_INTERVAL: u64 = 24 * 60 * 60;

/// Versi `major.minor.patch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// `v0.3.0` / `0.3.0`. Pre-release (`-rc1`) dan metadata (`+x`) ditolak.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().strip_prefix('v').unwrap_or(s.trim());
        let mut it = s.split('.');
        let v = Self(
            it.next()?.parse().ok()?,
            it.next()?.parse().ok()?,
            it.next()?.parse().ok()?,
        );
        it.next().is_none().then_some(v)
    }

    /// Versi binary yang sedang berjalan.
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("versi Cargo valid")
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        (self.0, self.1, self.2).cmp(&(o.0, o.1, o.2))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// Rilis terbaru dari API GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    pub notes: String,
    pub page: String,
    pub assets: Vec<Asset>,
}

impl Release {
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }
}

/// Parse JSON `GET /repos/:owner/:repo/releases/latest`.
pub fn parse_release(json: &str) -> Result<Release> {
    #[derive(Deserialize)]
    struct RawAsset {
        name: String,
        browser_download_url: String,
        #[serde(default)]
        size: u64,
    }
    #[derive(Deserialize)]
    struct Raw {
        tag_name: String,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        html_url: String,
        #[serde(default)]
        draft: bool,
        #[serde(default)]
        prerelease: bool,
        #[serde(default)]
        assets: Vec<RawAsset>,
    }
    let r: Raw = serde_json::from_str(json).context("unexpected response from GitHub")?;
    if r.draft || r.prerelease {
        bail!("latest release is a draft or pre-release");
    }
    let version = Version::parse(&r.tag_name)
        .with_context(|| format!("unexpected version tag \"{}\"", r.tag_name))?;
    Ok(Release {
        version,
        tag: r.tag_name,
        notes: r.body.unwrap_or_default().replace("\r\n", "\n"),
        page: r.html_url,
        assets: r
            .assets
            .into_iter()
            .map(|a| Asset {
                name: a.name,
                url: a.browser_download_url,
                size: a.size,
            })
            .collect(),
    })
}

/// Cara shelm dipasang, menentukan file rilis dan cara memasangnya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    /// Binary di folder yang bisa ditulis user (dari tar.gz): diganti langsung.
    Tarball,
    Pacman,
    Apt,
    /// `dnf` bila ada, selain itu `zypper`.
    Rpm {
        dnf: bool,
    },
    /// Tidak bisa diperbarui otomatis; alasan untuk ditampilkan.
    Manual(String),
}

impl InstallKind {
    /// Nama file rilis untuk versi `v`; `None` untuk `Manual`.
    pub fn asset_name(&self, v: Version) -> Option<String> {
        Some(match self {
            Self::Tarball => format!("shelm-{v}-x86_64-linux-musl.tar.gz"),
            Self::Pacman => format!("shelm-{v}-1-x86_64.pkg.tar.zst"),
            Self::Apt => format!("shelm_{v}-1_amd64.deb"),
            Self::Rpm { .. } => format!("shelm-{v}-1.x86_64.rpm"),
            Self::Manual(_) => return None,
        })
    }

    /// Nama package manager, untuk pesan ke user.
    pub fn tool(&self) -> Option<&'static str> {
        Some(match self {
            Self::Pacman => "pacman",
            Self::Apt => "apt",
            Self::Rpm { dnf: true } => "dnf",
            Self::Rpm { dnf: false } => "zypper",
            Self::Tarball | Self::Manual(_) => return None,
        })
    }

    /// Perintah pemasangan paket (dijalankan di terminal, dengan sudo).
    pub fn install_command(&self, file: &Path) -> Option<Vec<String>> {
        let f = file.display().to_string();
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Some(match self {
            Self::Pacman => v(&["sudo", "pacman", "-U", &f]),
            Self::Apt => v(&["sudo", "apt", "install", &f]),
            Self::Rpm { dnf: true } => v(&["sudo", "dnf", "install", &f]),
            // Paket tidak ditandatangani GPG; tanpa opsi ini zypper bertanya
            // dengan bawaan abort. Tanda tangan rilis sudah diverifikasi shelm.
            Self::Rpm { dnf: false } => {
                v(&["sudo", "zypper", "install", "--allow-unsigned-rpm", &f])
            }
            Self::Tarball | Self::Manual(_) => return None,
        })
    }
}

/// Isi `SHA256SUMS`: nama file → hash hex.
pub fn parse_sums(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let (hash, name) = l.trim().split_once(char::is_whitespace)?;
            let name = name.trim_start().trim_start_matches('*');
            (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| (name.to_string(), hash.to_ascii_lowercase()))
        })
        .collect()
}

/// Cocokkan sha256 `data` dengan entri `name` di `SHA256SUMS`.
pub fn check_file(sums: &[(String, String)], name: &str, data: &[u8]) -> Result<()> {
    let Some((_, want)) = sums.iter().find(|(n, _)| n == name) else {
        bail!("{name} is not listed in SHA256SUMS");
    };
    let got: String = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if &got != want {
        bail!("checksum mismatch for {name}");
    }
    Ok(())
}

/// Hasil pengecekan terakhir, di `~/.local/state/shelm/update.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCache {
    /// Detik sejak UNIX epoch; 0 = belum pernah.
    #[serde(default)]
    pub checked_at: u64,
    #[serde(default)]
    pub latest: Option<Release>,
}

impl UpdateCache {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let body = serde_json::to_vec_pretty(self)?;
        crate::persist::write_private_atomic(path, &[&body]).context("failed to save update.json")
    }

    /// Sudah waktunya cek lagi.
    pub fn due(&self, now: u64) -> bool {
        now.saturating_sub(self.checked_at) >= CHECK_INTERVAL || now < self.checked_at
    }

    /// Rilis yang lebih baru dari `current`, bila ada.
    pub fn newer_than(&self, current: Version) -> Option<&Release> {
        self.latest.as_ref().filter(|r| r.version > current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r###"{
      "tag_name": "v0.3.0", "html_url": "https://github.com/SukunDev/shelm/releases/tag/v0.3.0",
      "draft": false, "prerelease": false,
      "body": "## What's Changed\r\n* update by @a\r\n",
      "assets": [
        {"name": "SHA256SUMS", "browser_download_url": "https://x/SHA256SUMS", "size": 600},
        {"name": "shelm-0.3.0-x86_64-linux-musl.tar.gz", "browser_download_url": "https://x/t.tar.gz", "size": 4800000}
      ]
    }"###;

    #[test]
    fn versions() {
        let v = |s| Version::parse(s);
        assert_eq!(v("v0.3.0"), Some(Version(0, 3, 0)));
        assert_eq!(v(" 1.10.2 "), Some(Version(1, 10, 2)));
        assert!(v("1.10.2") > v("1.9.9"));
        assert!(v("0.2.1") > v("0.2.0"));
        for bad in ["0.3", "0.3.0.1", "v0.3.0-rc1", "x.y.z", ""] {
            assert_eq!(v(bad), None, "{bad}");
        }
        assert_eq!(Version(0, 3, 0).to_string(), "0.3.0");
        assert!(Version::current() >= Version(0, 2, 0));
    }

    #[test]
    fn release_json() {
        let r = parse_release(JSON).unwrap();
        assert_eq!(r.version, Version(0, 3, 0));
        assert_eq!(r.notes, "## What's Changed\n* update by @a\n");
        assert_eq!(r.asset("SHA256SUMS").unwrap().size, 600);
        let pre = JSON.replace("\"prerelease\": false", "\"prerelease\": true");
        assert!(parse_release(&pre).is_err());
        assert!(parse_release("{}").is_err());
        assert!(parse_release(&JSON.replace("v0.3.0\"", "nightly\"")).is_err());
    }

    #[test]
    fn assets_and_commands_per_install() {
        let v = Version(0, 3, 0);
        assert_eq!(
            InstallKind::Tarball.asset_name(v).unwrap(),
            "shelm-0.3.0-x86_64-linux-musl.tar.gz"
        );
        assert_eq!(
            InstallKind::Pacman.asset_name(v).unwrap(),
            "shelm-0.3.0-1-x86_64.pkg.tar.zst"
        );
        assert_eq!(
            InstallKind::Apt.asset_name(v).unwrap(),
            "shelm_0.3.0-1_amd64.deb"
        );
        assert_eq!(
            InstallKind::Rpm { dnf: true }.asset_name(v).unwrap(),
            "shelm-0.3.0-1.x86_64.rpm"
        );
        assert_eq!(InstallKind::Manual("x".into()).asset_name(v), None);
        let f = Path::new("/tmp/u/shelm.deb");
        assert_eq!(
            InstallKind::Apt.install_command(f).unwrap(),
            ["sudo", "apt", "install", "/tmp/u/shelm.deb"]
        );
        assert_eq!(
            InstallKind::Rpm { dnf: false }.install_command(f).unwrap(),
            [
                "sudo",
                "zypper",
                "install",
                "--allow-unsigned-rpm",
                "/tmp/u/shelm.deb"
            ]
        );
        assert_eq!(InstallKind::Tarball.install_command(f), None);
    }

    #[test]
    fn sums_and_checksums() {
        let data = b"hello";
        let h = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        let text = format!("{h}  shelm.tar.gz\n{h} *bin.deb\nrusak\n");
        let sums = parse_sums(&text);
        assert_eq!(sums.len(), 2);
        assert_eq!(sums[1].0, "bin.deb");
        check_file(&sums, "shelm.tar.gz", data).unwrap();
        assert_eq!(
            check_file(&sums, "shelm.tar.gz", b"hellO")
                .unwrap_err()
                .to_string(),
            "checksum mismatch for shelm.tar.gz"
        );
        assert_eq!(
            check_file(&sums, "other", data).unwrap_err().to_string(),
            "other is not listed in SHA256SUMS"
        );
    }

    #[test]
    fn cache_due_and_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("update.json");
        let mut c = UpdateCache::load(&p);
        assert!(c.due(1_000_000));
        c.checked_at = 1_000_000;
        c.latest = Some(parse_release(JSON).unwrap());
        assert!(!c.due(1_000_000 + CHECK_INTERVAL - 1));
        assert!(c.due(1_000_000 + CHECK_INTERVAL));
        assert!(c.due(10), "jam mundur: cek lagi");
        c.save(&p).unwrap();
        let back = UpdateCache::load(&p);
        assert_eq!(back, c);
        assert!(back.newer_than(Version(0, 2, 0)).is_some());
        assert!(back.newer_than(Version(0, 3, 0)).is_none());
        std::fs::write(&p, "{").unwrap();
        assert_eq!(UpdateCache::load(&p), UpdateCache::default());
    }
}
