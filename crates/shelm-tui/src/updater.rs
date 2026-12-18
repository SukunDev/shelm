//! I/O update (M22): ambil rilis terbaru dari GitHub, deteksi cara shelm
//! dipasang, unduh + verifikasi file rilis, dan ganti binary (instalasi
//! tar.gz). Semua fungsi di sini blocking; panggil lewat `spawn_blocking`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use shelm_core::update::{InstallKind, Release, check_file, parse_release, parse_sums};

const API: &str = "https://api.github.com/repos/SukunDev/shelm/releases/latest";
/// Batas ukuran unduhan (paket rilis ±5 MB).
const MAX_DOWNLOAD: u64 = 50 * 1024 * 1024;
const MAX_SMALL: u64 = 1024 * 1024;

/// URL API dan public key. Build debug boleh menimpanya lewat env untuk
/// pengujian dengan server rilis palsu (`SHELM_UPDATE_API`,
/// `SHELM_UPDATE_PUBKEY` = path file public key).
fn api_url() -> (String, bool) {
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("SHELM_UPDATE_API") {
        return (u, true);
    }
    (API.to_string(), false)
}

fn release_key() -> String {
    #[cfg(debug_assertions)]
    if let Ok(p) = std::env::var("SHELM_UPDATE_PUBKEY") {
        return std::fs::read_to_string(p).unwrap_or_default();
    }
    shelm_ssh::release::RELEASE_KEY.to_string()
}

fn agent(test_override: bool) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .user_agent(format!("shelm/{}", env!("CARGO_PKG_VERSION")))
        // Hanya HTTPS, kecuali server palsu saat pengujian (build debug).
        .https_only(!test_override)
        .build()
        .new_agent()
}

/// Error HTTP yang bisa dibaca user; teks asli ureq sebagai cadangan.
fn http_error(e: ureq::Error) -> anyhow::Error {
    match e {
        ureq::Error::StatusCode(404) => anyhow::anyhow!("no release found on GitHub"),
        ureq::Error::StatusCode(403 | 429) => {
            anyhow::anyhow!("GitHub rate limit reached, try again later")
        }
        ureq::Error::StatusCode(c) => anyhow::anyhow!("GitHub returned HTTP {c}"),
        ureq::Error::Io(_)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::Timeout(_) => anyhow::anyhow!("can't reach GitHub ({e})"),
        e => anyhow::anyhow!("{e}"),
    }
}

/// Ambil isi URL, maks `limit` byte; `progress` diisi byte yang sudah masuk.
fn get(
    agent: &ureq::Agent,
    url: &str,
    limit: u64,
    progress: Option<&AtomicU64>,
) -> Result<Vec<u8>> {
    let mut resp = agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(http_error)?;
    let mut reader = resp.body_mut().with_config().limit(limit).reader();
    let mut out = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).context("download interrupted")?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        if let Some(p) = progress {
            p.store(out.len() as u64, Ordering::Relaxed);
        }
    }
    Ok(out)
}

/// Rilis terbaru di GitHub.
pub fn fetch_latest() -> Result<Release> {
    let (url, test) = api_url();
    let body = get(&agent(test), &url, MAX_SMALL, None)?;
    parse_release(&String::from_utf8_lossy(&body))
}

fn tool_ok(cmd: &str, args: &[&std::ffi::OsStr]) -> bool {
    Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn has_tool(cmd: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("command -v {cmd}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Path binary shelm yang sedang berjalan (tanpa symlink).
pub fn current_exe() -> Result<PathBuf> {
    std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .context("shelm binary not found")
}

/// Tentukan cara shelm dipasang: milik package manager, binary yang bisa
/// ditulis (tar.gz), atau tidak bisa diperbarui otomatis. `exe` = path
/// binary yang dicatat saat start.
pub fn detect_install(exe: Option<PathBuf>) -> InstallKind {
    if std::env::consts::ARCH != "x86_64" {
        return InstallKind::Manual("updates are published for x86_64 only".into());
    }
    let Some(exe) = exe else {
        return InstallKind::Manual("shelm binary not found".into());
    };
    let e = exe.as_os_str();
    if tool_ok("pacman", &["-Qqo".as_ref(), e]) {
        return InstallKind::Pacman;
    }
    if tool_ok("dpkg", &["-S".as_ref(), e]) {
        return InstallKind::Apt;
    }
    if tool_ok("rpm", &["-qf".as_ref(), e]) {
        return InstallKind::Rpm {
            dnf: has_tool("dnf"),
        };
    }
    let dir = exe.parent().unwrap_or(Path::new("/"));
    match tempfile::Builder::new()
        .prefix(".shelm-write-")
        .tempfile_in(dir)
    {
        Ok(_) => InstallKind::Tarball,
        Err(_) => InstallKind::Manual(format!("no write access to {}", dir.display())),
    }
}

/// File rilis yang sudah diunduh dan lolos verifikasi.
pub struct Prepared {
    pub kind: InstallKind,
    pub release: Release,
    /// Folder sementara; dihapus saat `Prepared` dibuang.
    _dir: tempfile::TempDir,
    pub file: PathBuf,
}

/// Unduh file untuk `kind`, lalu verifikasi: tanda tangan `SHA256SUMS`
/// dengan kunci rilis, kemudian sha256 file. Tanpa keduanya, tidak ada yang
/// dikembalikan.
pub fn download(release: Release, kind: InstallKind, progress: Arc<AtomicU64>) -> Result<Prepared> {
    let Some(name) = kind.asset_name(release.version) else {
        bail!("this install can't be updated automatically");
    };
    let asset = release
        .asset(&name)
        .with_context(|| format!("{name} is missing from the release"))?
        .clone();
    let sums_url = release
        .asset("SHA256SUMS")
        .context("SHA256SUMS is missing from the release")?
        .url
        .clone();
    let sig_url = release
        .asset("SHA256SUMS.sig")
        .context("release is not signed (no SHA256SUMS.sig)")?
        .url
        .clone();
    let (_, test) = api_url();
    let agent = agent(test);
    let sums = get(&agent, &sums_url, MAX_SMALL, None)?;
    let sig = get(&agent, &sig_url, MAX_SMALL, None)?;
    shelm_ssh::release::verify(&release_key(), &sums, &sig)
        .context("release signature rejected")?;
    let data = get(&agent, &asset.url, MAX_DOWNLOAD, Some(&progress))?;
    check_file(&parse_sums(&String::from_utf8_lossy(&sums)), &name, &data)?;
    let dir = tempfile::Builder::new()
        .prefix("shelm-update-")
        .tempdir()
        .context("can't create a temp directory")?;
    let file = dir.path().join(&name);
    std::fs::write(&file, &data).context("can't save the download")?;
    Ok(Prepared {
        kind,
        release,
        _dir: dir,
        file,
    })
}

/// Ambil binary `shelm` dari arsip rilis `tar.gz`.
pub fn extract_binary(tar_gz: &Path) -> Result<Vec<u8>> {
    let f = std::fs::File::open(tar_gz)?;
    let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(f));
    for entry in ar.entries().context("can't read the archive")? {
        let entry = entry?;
        let is_bin = entry.header().entry_type().is_file()
            && entry.path()?.file_name().is_some_and(|n| n == "shelm");
        if is_bin {
            let mut out = Vec::new();
            entry.take(MAX_DOWNLOAD).read_to_end(&mut out)?;
            return Ok(out);
        }
    }
    bail!("archive has no shelm binary")
}

/// Ganti binary `exe` dengan `new_bin` secara atomik (rename di folder
/// yang sama). Binary yang sedang berjalan tetap jalan sampai di-restart.
pub fn replace_binary(exe: &Path, new_bin: &[u8]) -> Result<()> {
    use std::io::Write;
    let dir = exe.parent().context("bad binary path")?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".shelm-update-")
        .tempfile_in(dir)
        .with_context(|| format!("no write access to {}", dir.display()))?;
    tmp.write_all(new_bin)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tmp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o755))?;
    }
    tmp.as_file().sync_all()?;
    tmp.persist(exe).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        for (path, data) in entries {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o755);
            h.set_cksum();
            b.append_data(&mut h, path, *data).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn extracts_and_replaces_binary() {
        let dir = tempfile::tempdir().unwrap();
        let arc = dir.path().join("r.tar.gz");
        std::fs::write(
            &arc,
            tar_gz(&[
                ("shelm-0.3.0-x86_64-linux-musl/README.md", b"readme"),
                (
                    "shelm-0.3.0-x86_64-linux-musl/shelm",
                    b"#!/bin/sh\necho new\n",
                ),
            ]),
        )
        .unwrap();
        let bin = extract_binary(&arc).unwrap();
        assert_eq!(bin, b"#!/bin/sh\necho new\n");

        let exe = dir.path().join("shelm");
        std::fs::write(&exe, b"old").unwrap();
        replace_binary(&exe, &bin).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), bin);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&exe).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }
        // Tidak ada file sementara yang tertinggal.
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".shelm-update-")
            })
            .collect();
        assert!(left.is_empty());
    }

    #[test]
    fn archive_without_binary_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let arc = dir.path().join("r.tar.gz");
        std::fs::write(&arc, tar_gz(&[("x/README.md", b"r")])).unwrap();
        assert_eq!(
            extract_binary(&arc).unwrap_err().to_string(),
            "archive has no shelm binary"
        );
        std::fs::write(&arc, b"not gzip").unwrap();
        assert!(extract_binary(&arc).is_err());
    }
}
