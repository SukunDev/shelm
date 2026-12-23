//! Verifikasi checksum setelah transfer yang dilanjutkan (resume), M44.
//!
//! Resume hanya menambahkan byte di belakang file tujuan, jadi bagian yang
//! sudah ada tidak pernah diperiksa. Setelah copy selesai, SHA-256 sumber dan
//! tujuan dibandingkan untuk setiap file yang dilanjutkan atau dilewati
//! (ukuran sama). Hasil per file:
//! - **verified**: checksum sama;
//! - **mismatch**: checksum beda (file tujuan dibiarkan; transfer gagal);
//! - **unverified**: tidak bisa diperiksa (dibatalkan, file tidak terbaca).
//!   Tidak pernah dianggap berhasil.
//!
//! Sisi remote di-hash di server lebih dulu (`sha256sum`, lalu `shasum -a 256`,
//! lalu `openssl dgst -sha256`), sehingga isi file tidak perlu diunduh. Bila
//! server tidak bisa menjalankan perintah (mis. akun SFTP-only), file dibaca
//! ulang lewat SFTP dan di-hash di sini.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use tracing::{debug, info, warn};

use crate::Connection;
use crate::files::{CheckPair, Fs, Progress, file_name};

/// Hasil verifikasi semua file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct VerifyReport {
    pub verified: usize,
    /// File yang checksum-nya beda.
    pub mismatched: Vec<CheckPair>,
    /// (path tujuan, alasan) untuk file yang tidak bisa diperiksa.
    pub unverified: Vec<(String, String)>,
}

/// Satu sisi transfer: filesystem dan koneksi untuk perintah di server
/// (`None` untuk lokal).
pub struct Side<'a> {
    pub fs: &'a Fs,
    pub conn: Option<&'a Connection>,
}

const BUF: usize = 256 * 1024;

/// Bandingkan SHA-256 setiap pasangan. Pembatalan lewat `progress` membuat
/// file yang tersisa `unverified`.
pub async fn verify(
    src: Side<'_>,
    dst: Side<'_>,
    pairs: &[CheckPair],
    progress: &Progress,
) -> VerifyReport {
    let mut report = VerifyReport::default();
    progress.verifying.store(true, Ordering::Relaxed);
    progress
        .verify_total
        .store(pairs.iter().map(|p| p.size * 2).sum(), Ordering::Relaxed);
    progress.verify_done.store(0, Ordering::Relaxed);
    // Perintah hash di server dicoba sekali per sisi; bila gagal, sisa file
    // langsung dibaca ulang lewat SFTP.
    let src_exec = AtomicBool::new(src.conn.is_some());
    let dst_exec = AtomicBool::new(dst.conn.is_some());
    for p in pairs {
        if progress.is_cancelled() {
            report
                .unverified
                .push((p.dst.clone(), "verification canceled".into()));
            continue;
        }
        let name = file_name(&p.dst).to_string();
        progress.begin_verify(&name);
        let a = hash(&src, &src_exec, &p.src, p.size, progress).await;
        let b = match &a {
            Ok(_) => hash(&dst, &dst_exec, &p.dst, p.size, progress).await,
            Err(_) => Err(anyhow::anyhow!("skipped")),
        };
        progress.end_verify(&name);
        match (a, b) {
            (Ok(x), Ok(y)) if x == y => {
                debug!(file = %p.dst, "checksum cocok");
                report.verified += 1;
            }
            (Ok(_), Ok(_)) => {
                warn!(file = %p.dst, "checksum beda");
                report.mismatched.push(p.clone());
            }
            (Err(e), _) | (_, Err(e)) => {
                let why = if progress.is_cancelled() {
                    "verification canceled".to_string()
                } else {
                    crate::files::err_text(&e)
                };
                report.unverified.push((p.dst.clone(), why));
            }
        }
    }
    progress.verifying.store(false, Ordering::Relaxed);
    info!(
        verified = report.verified,
        mismatched = report.mismatched.len(),
        unverified = report.unverified.len(),
        "verifikasi resume selesai"
    );
    report
}

/// SHA-256 satu file di satu sisi.
async fn hash(
    side: &Side<'_>,
    use_exec: &AtomicBool,
    path: &str,
    size: u64,
    progress: &Progress,
) -> Result<[u8; 32]> {
    if let Some(conn) = side.conn
        && use_exec.load(Ordering::Relaxed)
    {
        match remote_hash(conn, path, progress).await {
            Ok(Some(h)) => {
                progress.verify_done.fetch_add(size, Ordering::Relaxed);
                return Ok(h);
            }
            Ok(None) => {
                debug!("perintah hash tidak tersedia di server, baca ulang lewat SFTP");
                use_exec.store(false, Ordering::Relaxed);
            }
            Err(e) => return Err(e),
        }
    }
    stream_hash(side.fs, path, progress).await
}

/// Hash dengan membaca isi file (lokal, atau lewat SFTP).
async fn stream_hash(fs: &Fs, path: &str, progress: &Progress) -> Result<[u8; 32]> {
    let mut r = fs.open_read_at(path, 0).await?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; BUF];
    loop {
        if progress.is_cancelled() {
            bail!("verification canceled");
        }
        let n = r
            .read(&mut buf)
            .await
            .with_context(|| format!("failed to read {path}"))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        progress.verify_done.fetch_add(n as u64, Ordering::Relaxed);
    }
    Ok(h.finalize().into())
}

/// Hash di server. `Ok(None)` = tidak ada perintah hash yang jalan (lanjut
/// lewat SFTP); error = pembatalan.
async fn remote_hash(
    conn: &Connection,
    path: &str,
    progress: &Progress,
) -> Result<Option<[u8; 32]>> {
    let cmd = remote_command(path);
    let out = Arc::new(std::sync::Mutex::new(Vec::new()));
    let run = exec_eof(conn, &cmd, out.clone());
    tokio::pin!(run);
    // Perintah bisa lama untuk file besar: periksa pembatalan berkala.
    let status = loop {
        tokio::select! {
            r = &mut run => break r,
            _ = tokio::time::sleep(Duration::from_millis(200)) => {
                if progress.is_cancelled() {
                    bail!("verification canceled");
                }
            }
        }
    };
    let text = String::from_utf8_lossy(&out.lock().unwrap()).into_owned();
    match status {
        Ok(Some(0)) => Ok(parse_hash(&text)),
        Ok(_) | Err(_) => {
            debug!(output = %text.trim(), "perintah hash di server gagal");
            Ok(None)
        }
    }
}

/// Jalankan `cmd` dengan stdin langsung ditutup (EOF). Akun SFTP-only
/// (`ForceCommand internal-sftp`) menjalankan `internal-sftp` untuk setiap
/// exec, yang menunggu input selamanya tanpa EOF. Output dibatasi 4 KB.
async fn exec_eof(
    conn: &Connection,
    cmd: &str,
    out: Arc<std::sync::Mutex<Vec<u8>>>,
) -> Result<Option<u32>> {
    use russh::ChannelMsg;
    let mut ch = conn.channel_open_session().await?;
    ch.exec(true, cmd).await?;
    ch.eof().await?;
    let mut status = None;
    while let Some(msg) = ch.wait().await {
        match msg {
            ChannelMsg::Data { data } => {
                let mut o = out.lock().unwrap();
                let room = 4096usize.saturating_sub(o.len());
                o.extend_from_slice(&data[..data.len().min(room)]);
            }
            ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
            ChannelMsg::Close => break,
            _ => {}
        }
    }
    Ok(status)
}

/// Perintah hash untuk shell POSIX dan fish. Path absolut, dikutip tunggal.
fn remote_command(path: &str) -> String {
    let q = format!("'{}'", path.replace('\'', r"'\''"));
    format!(
        "sha256sum {q} 2>/dev/null || shasum -a 256 {q} 2>/dev/null || openssl dgst -sha256 -r {q}"
    )
}

/// Token pertama berupa 64 digit hex (format `sha256sum`, `shasum`, dan
/// `openssl dgst -r`).
fn parse_hash(out: &str) -> Option<[u8; 32]> {
    let tok = out.split_whitespace().next()?;
    if tok.len() != 64 {
        return None;
    }
    let mut h = [0u8; 32];
    for (i, b) in h.iter_mut().enumerate() {
        *b = u8::from_str_radix(tok.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{CopyMode, Item, copy, join};

    #[test]
    fn hash_output_and_quoting() {
        let hex = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let want: [u8; 32] = Sha256::digest(b"").into();
        assert_eq!(parse_hash(&format!("{hex}  /tmp/x\n")), Some(want));
        assert_eq!(parse_hash(&format!("{hex} */tmp/x")), Some(want));
        assert_eq!(parse_hash("sha256sum: not found"), None);
        assert_eq!(parse_hash(""), None);
        assert_eq!(parse_hash(&hex[..63]), None);
        assert_eq!(
            remote_command("/a b/it's"),
            "sha256sum '/a b/it'\\''s' 2>/dev/null || shasum -a 256 '/a b/it'\\''s' 2>/dev/null || openssl dgst -sha256 -r '/a b/it'\\''s'"
        );
    }

    #[tokio::test]
    async fn resume_then_verify_detects_corrupt_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let (src, out) = (join(root, "src"), join(root, "out"));
        std::fs::create_dir(&src).unwrap();
        std::fs::create_dir(&out).unwrap();
        let a: Vec<u8> = (0..400_000u32).map(|i| (i % 251) as u8).collect();
        let b: Vec<u8> = (0..300_000u32).map(|i| (i % 13) as u8).collect();
        let c = vec![5u8; 2_000];
        let fresh = vec![9u8; 1_000];
        for (n, d) in [("a", &a), ("b", &b), ("c", &c), ("fresh", &fresh)] {
            std::fs::write(format!("{src}/{n}"), d).unwrap();
        }
        // a: parsial yang benar; b: parsial dengan byte rusak di awal;
        // c: ukuran sama tetapi isi beda; fresh: belum ada (tidak diverifikasi).
        std::fs::write(format!("{out}/a"), &a[..150_000]).unwrap();
        let mut bad = b[..100_000].to_vec();
        bad[10] ^= 0xff;
        std::fs::write(format!("{out}/b"), &bad).unwrap();
        std::fs::write(format!("{out}/c"), vec![6u8; 2_000]).unwrap();
        let items: Vec<Item> = ["a", "b", "c", "fresh"]
            .iter()
            .map(|n| Item {
                path: join(&src, n),
                is_dir: false,
                size: std::fs::metadata(join(&src, n)).unwrap().len(),
            })
            .collect();
        let p = Progress::default();
        let rep = copy(&Fs::Local, &Fs::Local, &items, &out, &p, CopyMode::Resume)
            .await
            .unwrap();
        let names: Vec<&str> = rep.to_verify.iter().map(|c| file_name(&c.dst)).collect();
        assert_eq!(
            names,
            ["a", "b", "c"],
            "fresh disalin penuh, tidak perlu verifikasi"
        );
        let side = || Side {
            fs: &Fs::Local,
            conn: None,
        };
        let v = verify(side(), side(), &rep.to_verify, &p).await;
        assert_eq!(v.verified, 1);
        let bad: Vec<&str> = v.mismatched.iter().map(|c| file_name(&c.dst)).collect();
        assert_eq!(bad, ["b", "c"]);
        assert!(v.unverified.is_empty());
        assert!(!p.verifying.load(Ordering::Relaxed));
        assert_eq!(
            p.verify_done.load(Ordering::Relaxed),
            p.verify_total.load(Ordering::Relaxed)
        );
        // Dibatalkan: semua tersisa unverified, bukan verified.
        let p2 = Progress::default();
        p2.cancel();
        let v2 = verify(side(), side(), &rep.to_verify, &p2).await;
        assert_eq!(v2.verified, 0);
        assert_eq!(v2.unverified.len(), 3);
        assert!(
            v2.unverified
                .iter()
                .all(|(_, why)| why == "verification canceled")
        );
        // Overwrite tidak menghasilkan apa pun untuk diverifikasi.
        let rep2 = copy(
            &Fs::Local,
            &Fs::Local,
            &items,
            &out,
            &Progress::default(),
            CopyMode::Overwrite,
        )
        .await
        .unwrap();
        assert!(rep2.to_verify.is_empty());
    }
}
