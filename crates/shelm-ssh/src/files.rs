//! Filesystem lokal & remote (SFTP) dengan antarmuka yang sama, plus transfer
//! file/direktori rekursif dengan progress.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context, Result, bail};
pub use russh_sftp::client::SftpSession;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::Connection;

/// Buka subsystem SFTP di atas koneksi yang ada.
pub async fn open_sftp(conn: &Connection) -> Result<Arc<SftpSession>> {
    let ch = conn.channel_open_session().await?;
    ch.request_subsystem(true, "sftp").await?;
    let sftp = SftpSession::new(ch.into_stream())
        .await
        .context("server menolak subsystem SFTP")?;
    Ok(Arc::new(sftp))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub is_link: bool,
    pub size: u64,
    /// Detik sejak epoch.
    pub mtime: Option<u64>,
    pub perms: Option<u32>,
}

#[derive(Clone)]
pub enum Fs {
    Local,
    Remote(Arc<SftpSession>),
}

type Reader = Pin<Box<dyn AsyncRead + Send>>;
type Writer = Pin<Box<dyn AsyncWrite + Send>>;

/// Gabung path gaya POSIX (lokal Linux & remote).
pub fn join(base: &str, name: &str) -> String {
    if base.ends_with('/') {
        format!("{base}{name}")
    } else {
        format!("{base}/{name}")
    }
}

/// Direktori induk; root tetap root.
pub fn parent(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => trimmed[..i].to_string(),
    }
}

fn file_name(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
}

impl Fs {
    pub fn is_remote(&self) -> bool {
        matches!(self, Fs::Remote(_))
    }

    /// Isi direktori (tanpa `.` dan `..`), urut: direktori dulu, lalu nama.
    pub async fn list(&self, path: &str) -> Result<Vec<FileEntry>> {
        let mut out = match self {
            Fs::Local => {
                let mut rd = tokio::fs::read_dir(path)
                    .await
                    .with_context(|| format!("tidak bisa membuka {path}"))?;
                let mut v = Vec::new();
                while let Some(e) = rd.next_entry().await? {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let lmeta = e.metadata().await.ok();
                    let is_link = e.file_type().await.map(|t| t.is_symlink()).unwrap_or(false);
                    // Ikuti symlink untuk menentukan apakah direktori.
                    let meta = if is_link {
                        tokio::fs::metadata(e.path()).await.ok().or(lmeta)
                    } else {
                        lmeta
                    };
                    let (is_dir, size, mtime, perms) = match &meta {
                        Some(m) => (m.is_dir(), m.len(), mtime_of(m), perms_of(m)),
                        None => (false, 0, None, None),
                    };
                    v.push(FileEntry {
                        name,
                        is_dir,
                        is_link,
                        size,
                        mtime,
                        perms,
                    });
                }
                v
            }
            Fs::Remote(s) => {
                let rd = s
                    .read_dir(path)
                    .await
                    .with_context(|| format!("tidak bisa membuka {path}"))?;
                let mut v = Vec::new();
                for e in rd {
                    let name = e.file_name().to_string();
                    if name == "." || name == ".." {
                        continue;
                    }
                    let m = e.metadata();
                    let is_link = m.file_type().is_symlink();
                    let is_dir = if is_link {
                        s.metadata(join(path, &name))
                            .await
                            .map(|t| t.file_type().is_dir())
                            .unwrap_or(false)
                    } else {
                        m.file_type().is_dir()
                    };
                    v.push(FileEntry {
                        name,
                        is_dir,
                        is_link,
                        size: m.size.unwrap_or(0),
                        mtime: m.mtime.map(u64::from),
                        perms: m.permissions,
                    });
                }
                v
            }
        };
        out.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(out)
    }

    /// Direktori awal: home lokal, atau direktori login di remote.
    pub async fn home(&self) -> String {
        match self {
            Fs::Local => std::env::var("HOME").unwrap_or_else(|_| "/".into()),
            Fs::Remote(s) => s
                .canonicalize(".")
                .await
                .map(|p| p.to_string())
                .unwrap_or_else(|_| "/".into()),
        }
    }

    pub async fn exists(&self, path: &str) -> bool {
        match self {
            Fs::Local => tokio::fs::symlink_metadata(path).await.is_ok(),
            Fs::Remote(s) => s.try_exists(path).await.unwrap_or(false),
        }
    }

    pub async fn mkdir(&self, path: &str) -> Result<()> {
        match self {
            Fs::Local => tokio::fs::create_dir(path)
                .await
                .with_context(|| format!("gagal membuat {path}")),
            Fs::Remote(s) => s
                .create_dir(path)
                .await
                .with_context(|| format!("gagal membuat {path}")),
        }
    }

    async fn mkdir_if_missing(&self, path: &str) -> Result<()> {
        if self.exists(path).await {
            Ok(())
        } else {
            self.mkdir(path).await
        }
    }

    pub async fn rename(&self, from: &str, to: &str) -> Result<()> {
        if self.exists(to).await {
            bail!("{} sudah ada", file_name(to));
        }
        match self {
            Fs::Local => tokio::fs::rename(from, to)
                .await
                .context("gagal mengganti nama"),
            Fs::Remote(s) => s.rename(from, to).await.context("gagal mengganti nama"),
        }
    }

    /// Hapus file atau direktori (rekursif).
    pub async fn remove(&self, path: &str, is_dir: bool) -> Result<()> {
        if path == "/" || path.is_empty() {
            bail!("menolak menghapus root");
        }
        match self {
            Fs::Local if is_dir => tokio::fs::remove_dir_all(path)
                .await
                .with_context(|| format!("gagal menghapus {path}")),
            Fs::Local => tokio::fs::remove_file(path)
                .await
                .with_context(|| format!("gagal menghapus {path}")),
            Fs::Remote(s) if is_dir => {
                // Kumpulkan isi dulu, lalu hapus dari yang terdalam.
                let mut dirs = vec![path.to_string()];
                let mut i = 0;
                while i < dirs.len() {
                    let d = dirs[i].clone();
                    for e in self.list(&d).await? {
                        let p = join(&d, &e.name);
                        if e.is_dir && !e.is_link {
                            dirs.push(p);
                        } else {
                            s.remove_file(&p)
                                .await
                                .with_context(|| format!("gagal menghapus {p}"))?;
                        }
                    }
                    i += 1;
                }
                for d in dirs.iter().rev() {
                    s.remove_dir(d.as_str())
                        .await
                        .with_context(|| format!("gagal menghapus {d}"))?;
                }
                Ok(())
            }
            Fs::Remote(s) => s
                .remove_file(path)
                .await
                .with_context(|| format!("gagal menghapus {path}")),
        }
    }

    async fn open_read(&self, path: &str) -> Result<Reader> {
        Ok(match self {
            Fs::Local => Box::pin(
                tokio::fs::File::open(path)
                    .await
                    .with_context(|| format!("gagal membaca {path}"))?,
            ),
            Fs::Remote(s) => Box::pin(
                s.open(path)
                    .await
                    .with_context(|| format!("gagal membaca {path}"))?,
            ),
        })
    }

    async fn create_write(&self, path: &str) -> Result<Writer> {
        Ok(match self {
            Fs::Local => Box::pin(
                tokio::fs::File::create(path)
                    .await
                    .with_context(|| format!("gagal menulis {path}"))?,
            ),
            Fs::Remote(s) => Box::pin(
                s.create(path)
                    .await
                    .with_context(|| format!("gagal menulis {path}"))?,
            ),
        })
    }
}

#[cfg(unix)]
fn perms_of(m: &std::fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(m.permissions().mode())
}

#[cfg(not(unix))]
fn perms_of(_: &std::fs::Metadata) -> Option<u32> {
    None
}

fn mtime_of(m: &std::fs::Metadata) -> Option<u64> {
    m.modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// Progress transfer yang bisa dibaca UI kapan saja.
#[derive(Default)]
pub struct Progress {
    pub total_bytes: AtomicU64,
    pub done_bytes: AtomicU64,
    pub total_files: AtomicU64,
    pub done_files: AtomicU64,
    pub cancelled: AtomicBool,
    pub current: std::sync::Mutex<String>,
}

impl Progress {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// Item sumber transfer.
#[derive(Debug, Clone)]
pub struct Item {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

const BUF: usize = 256 * 1024;

/// Salin `items` dari `src` ke direktori `dst_dir` di `dst`. Direktori
/// disalin rekursif; file yang sudah ada ditimpa.
pub async fn copy(
    src: &Fs,
    dst: &Fs,
    items: &[Item],
    dst_dir: &str,
    progress: &Progress,
) -> Result<()> {
    // Rencana: (sumber, tujuan, ukuran) untuk file; direktori dibuat lebih dulu.
    let mut files: Vec<(String, String, u64)> = Vec::new();
    let mut dirs: Vec<String> = Vec::new();
    for it in items {
        let target = join(dst_dir, file_name(&it.path));
        if !it.is_dir {
            files.push((it.path.clone(), target, it.size));
            continue;
        }
        dirs.push(target.clone());
        let mut stack = vec![(it.path.clone(), target)];
        while let Some((s, d)) = stack.pop() {
            for e in src.list(&s).await? {
                let (sp, dp) = (join(&s, &e.name), join(&d, &e.name));
                if e.is_dir && !e.is_link {
                    dirs.push(dp.clone());
                    stack.push((sp, dp));
                } else if !e.is_dir {
                    files.push((sp, dp, e.size));
                }
            }
            if progress.is_cancelled() {
                bail!("dibatalkan");
            }
        }
    }
    progress
        .total_bytes
        .store(files.iter().map(|f| f.2).sum(), Ordering::Relaxed);
    progress
        .total_files
        .store(files.len() as u64, Ordering::Relaxed);

    for d in &dirs {
        dst.mkdir_if_missing(d).await?;
    }
    let mut buf = vec![0u8; BUF];
    for (s, d, _) in &files {
        if progress.is_cancelled() {
            bail!("dibatalkan");
        }
        *progress.current.lock().unwrap() = file_name(s).to_string();
        let mut r = src.open_read(s).await?;
        let mut w = dst.create_write(d).await?;
        loop {
            if progress.is_cancelled() {
                let _ = w.shutdown().await;
                bail!("dibatalkan");
            }
            let n = r
                .read(&mut buf)
                .await
                .with_context(|| format!("gagal membaca {s}"))?;
            if n == 0 {
                break;
            }
            w.write_all(&buf[..n])
                .await
                .with_context(|| format!("gagal menulis {d}"))?;
            progress.done_bytes.fetch_add(n as u64, Ordering::Relaxed);
        }
        w.shutdown()
            .await
            .with_context(|| format!("gagal menutup {d}"))?;
        progress.done_files.fetch_add(1, Ordering::Relaxed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_helpers() {
        assert_eq!(join("/a", "b"), "/a/b");
        assert_eq!(join("/", "b"), "/b");
        assert_eq!(parent("/a/b"), "/a");
        assert_eq!(parent("/a"), "/");
        assert_eq!(parent("/"), "/");
        assert_eq!(parent("/a/b/"), "/a");
        assert_eq!(file_name("/a/b.txt"), "b.txt");
    }

    #[tokio::test]
    async fn local_copy_recursive_and_remove() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let src = join(root, "src");
        std::fs::create_dir_all(format!("{src}/sub/deep")).unwrap();
        std::fs::write(format!("{src}/a.txt"), b"halo").unwrap();
        std::fs::write(format!("{src}/sub/deep/b.bin"), vec![7u8; 300_000]).unwrap();
        let dst = join(root, "dst");
        std::fs::create_dir(&dst).unwrap();

        let fs = Fs::Local;
        let listing = fs.list(&src).await.unwrap();
        assert_eq!(
            listing.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["sub", "a.txt"]
        );

        let p = Progress::default();
        let items = vec![Item {
            path: src.clone(),
            is_dir: true,
            size: 0,
        }];
        copy(&fs, &fs, &items, &dst, &p).await.unwrap();
        assert_eq!(std::fs::read(format!("{dst}/src/a.txt")).unwrap(), b"halo");
        assert_eq!(
            std::fs::read(format!("{dst}/src/sub/deep/b.bin"))
                .unwrap()
                .len(),
            300_000
        );
        assert_eq!(p.done_bytes.load(Ordering::Relaxed), 300_004);
        assert_eq!(p.done_files.load(Ordering::Relaxed), 2);

        fs.rename(&format!("{dst}/src"), &format!("{dst}/renamed"))
            .await
            .unwrap();
        assert!(
            fs.rename(&format!("{dst}/renamed"), &format!("{dst}/renamed"))
                .await
                .is_err()
        );
        fs.remove(&format!("{dst}/renamed"), true).await.unwrap();
        assert!(!fs.exists(&format!("{dst}/renamed")).await);
        assert!(fs.remove("/", true).await.is_err());
    }

    #[tokio::test]
    async fn cancelled_copy_stops() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        std::fs::write(format!("{root}/f"), b"x").unwrap();
        std::fs::create_dir(format!("{root}/out")).unwrap();
        let p = Progress::default();
        p.cancel();
        let items = vec![Item {
            path: format!("{root}/f"),
            is_dir: false,
            size: 1,
        }];
        assert!(
            copy(&Fs::Local, &Fs::Local, &items, &format!("{root}/out"), &p)
                .await
                .is_err()
        );
    }
}
