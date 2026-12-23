//! Filesystem lokal & remote (SFTP) dengan antarmuka yang sama, plus transfer
//! file/direktori rekursif dengan progress.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context, Result, bail};
use futures::TryStreamExt;
pub use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileAttributes, OpenFlags};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt};

use crate::Connection;

/// Teks error untuk UI, seperti `{e:#}`, tetapi status SFTP yang pesannya
/// sama dengan nama kodenya ("Permission denied: Permission denied") cukup
/// ditulis sekali.
pub fn err_text(e: &anyhow::Error) -> String {
    use russh_sftp::client::error::Error as SftpError;
    e.chain()
        .map(|c| match c.downcast_ref::<SftpError>() {
            Some(SftpError::Status(st)) => {
                let code = st.status_code.to_string();
                let msg = st.error_message.trim();
                if msg.is_empty() || msg.eq_ignore_ascii_case(&code) {
                    code
                } else {
                    msg.to_string()
                }
            }
            _ => c.to_string(),
        })
        .collect::<Vec<_>>()
        .join(": ")
}

/// Buka subsystem SFTP di atas koneksi yang ada.
pub async fn open_sftp(conn: &Connection) -> Result<Arc<SftpSession>> {
    let ch = conn.channel_open_session().await?;
    ch.request_subsystem(true, "sftp").await?;
    let sftp = SftpSession::new(ch.into_stream())
        .await
        .context("server does not support SFTP")?;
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

pub type Reader = Pin<Box<dyn AsyncRead + Send>>;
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

pub(crate) fn file_name(path: &str) -> &str {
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
                    .with_context(|| format!("failed to open {path}"))?;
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
                    .with_context(|| format!("failed to open {path}"))?;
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
                .with_context(|| format!("failed to create {path}")),
            Fs::Remote(s) => s
                .create_dir(path)
                .await
                .with_context(|| format!("failed to create {path}")),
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
            bail!("{} already exists", file_name(to));
        }
        match self {
            Fs::Local => tokio::fs::rename(from, to)
                .await
                .context("failed to rename"),
            Fs::Remote(s) => s.rename(from, to).await.context("failed to rename"),
        }
    }

    /// Hapus file atau direktori (rekursif).
    pub async fn remove(&self, path: &str, is_dir: bool) -> Result<()> {
        if path == "/" || path.is_empty() {
            bail!("cannot delete root");
        }
        match self {
            Fs::Local if is_dir => tokio::fs::remove_dir_all(path)
                .await
                .with_context(|| format!("failed to delete {path}")),
            Fs::Local => tokio::fs::remove_file(path)
                .await
                .with_context(|| format!("failed to delete {path}")),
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
                                .with_context(|| format!("failed to delete {p}"))?;
                        }
                    }
                    i += 1;
                }
                for d in dirs.iter().rev() {
                    s.remove_dir(d.as_str())
                        .await
                        .with_context(|| format!("failed to delete {d}"))?;
                }
                Ok(())
            }
            Fs::Remote(s) => s
                .remove_file(path)
                .await
                .with_context(|| format!("failed to delete {path}")),
        }
    }

    /// Ubah permission (bit `0o7777`; jenis file tidak tersentuh).
    pub async fn chmod(&self, path: &str, mode: u32) -> Result<()> {
        let mode = mode & 0o7777;
        match self {
            #[cfg(unix)]
            Fs::Local => {
                use std::os::unix::fs::PermissionsExt;
                tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
                    .await
                    .with_context(|| format!("failed to change permissions of {path}"))
            }
            #[cfg(not(unix))]
            Fs::Local => bail!("local chmod not supported on this system"),
            Fs::Remote(s) => {
                let attrs = FileAttributes {
                    permissions: Some(mode),
                    ..FileAttributes::empty()
                };
                s.set_metadata(path, attrs)
                    .await
                    .with_context(|| format!("failed to change permissions of {path}"))
            }
        }
    }

    /// Semua isi `root` (rekursif), urut dari atas ke bawah: `(path, is_dir)`.
    /// Symlink dilewati sama sekali (tidak diikuti dan tidak diubah), agar
    /// operasi rekursif tidak keluar dari folder yang dipilih.
    pub async fn walk(&self, root: &str) -> Result<Vec<(String, bool)>> {
        let mut out: Vec<(String, bool)> = Vec::new();
        let mut dirs = vec![root.to_string()];
        while let Some(d) = dirs.pop() {
            for e in self.list(&d).await? {
                if e.is_link {
                    continue;
                }
                let p = join(&d, &e.name);
                if e.is_dir {
                    dirs.push(p.clone());
                }
                out.push((p, e.is_dir));
            }
        }
        Ok(out)
    }

    /// Terapkan `f` ke `path`, dan bila `recursive` dan `path` direktori, ke
    /// seluruh isinya juga. Isi dibaca lebih dulu, lalu diubah dari yang
    /// terdalam, agar mode tanpa `x` pada direktori tidak menghalangi
    /// pembacaan isinya. Mengembalikan jumlah item yang diubah.
    async fn apply_tree<F, Fut>(
        &self,
        path: &str,
        is_dir: bool,
        recursive: bool,
        f: F,
    ) -> Result<usize>
    where
        F: Fn(String, bool) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        let mut all = if recursive && is_dir {
            self.walk(path).await?
        } else {
            Vec::new()
        };
        all.insert(0, (path.to_string(), is_dir));
        for (p, d) in all.iter().rev() {
            f(p.clone(), *d).await?;
        }
        Ok(all.len())
    }

    /// chmod dengan mode terpisah untuk direktori dan file (mis. 755 / 644).
    pub async fn chmod_tree(
        &self,
        path: &str,
        is_dir: bool,
        recursive: bool,
        (dir_mode, file_mode): (u32, u32),
    ) -> Result<usize> {
        self.apply_tree(path, is_dir, recursive, |p, d| async move {
            self.chmod(&p, if d { dir_mode } else { file_mode }).await
        })
        .await
    }

    /// Ganti pemilik dan/atau grup (id numerik). `None` = tidak diubah.
    pub async fn chown(&self, path: &str, uid: Option<u32>, gid: Option<u32>) -> Result<()> {
        if uid.is_none() && gid.is_none() {
            return Ok(());
        }
        match self {
            #[cfg(unix)]
            Fs::Local => {
                let path = path.to_string();
                tokio::task::spawn_blocking(move || {
                    std::os::unix::fs::chown(&path, uid, gid).map_err(|e| (path, e))
                })
                .await?
                .map_err(|(p, e)| {
                    anyhow::Error::new(e).context(format!("failed to change owner of {p}"))
                })
            }
            #[cfg(not(unix))]
            Fs::Local => bail!("local chown not supported on this system"),
            Fs::Remote(s) => {
                // SFTP selalu mengirim uid dan gid berpasangan (nilai kosong
                // terkirim sebagai 0 = root), jadi lengkapi dari stat dulu.
                let (uid, gid) = match (uid, gid) {
                    (Some(u), Some(g)) => (u, g),
                    _ => {
                        let m = s
                            .metadata(path)
                            .await
                            .with_context(|| format!("failed to read {path}"))?;
                        match (uid.or(m.uid), gid.or(m.gid)) {
                            (Some(u), Some(g)) => (u, g),
                            _ => bail!("server did not report the current owner of {path}"),
                        }
                    }
                };
                let attrs = FileAttributes {
                    uid: Some(uid),
                    gid: Some(gid),
                    ..FileAttributes::empty()
                };
                s.set_metadata(path, attrs)
                    .await
                    .with_context(|| format!("failed to change owner of {path}"))
            }
        }
    }

    pub async fn chown_tree(
        &self,
        path: &str,
        is_dir: bool,
        recursive: bool,
        (uid, gid): (Option<u32>, Option<u32>),
    ) -> Result<usize> {
        self.apply_tree(path, is_dir, recursive, |p, _| async move {
            self.chown(&p, uid, gid).await
        })
        .await
    }

    /// Ukuran file biasa di `path`; `None` bila tidak ada atau bukan file.
    pub async fn file_size(&self, path: &str) -> Option<u64> {
        match self {
            Fs::Local => {
                let m = tokio::fs::metadata(path).await.ok()?;
                m.is_file().then_some(m.len())
            }
            Fs::Remote(s) => {
                let m = s.metadata(path).await.ok()?;
                (!m.file_type().is_dir()).then(|| m.size.unwrap_or(0))
            }
        }
    }

    /// Tanda versi file: `(ukuran, mtime)`. Dipakai untuk mendeteksi file
    /// yang berubah di tempat lain selama diedit.
    pub async fn stat_sig(&self, path: &str) -> Result<(u64, Option<u64>)> {
        match self {
            Fs::Local => {
                let m = tokio::fs::metadata(path)
                    .await
                    .with_context(|| format!("failed to read {path}"))?;
                Ok((m.len(), mtime_of(&m)))
            }
            Fs::Remote(s) => {
                let m = s
                    .metadata(path)
                    .await
                    .with_context(|| format!("failed to read {path}"))?;
                Ok((m.size.unwrap_or(0), m.mtime.map(u64::from)))
            }
        }
    }

    /// Baca seluruh isi file; gagal bila lebih dari `limit` byte.
    pub async fn read_all(&self, path: &str, limit: u64) -> Result<Vec<u8>> {
        let mut r = self.open_read_at(path, 0).await?;
        let mut out = Vec::new();
        (&mut r)
            .take(limit + 1)
            .read_to_end(&mut out)
            .await
            .with_context(|| format!("failed to read {path}"))?;
        if out.len() as u64 > limit {
            bail!("file larger than {}", human(limit));
        }
        Ok(out)
    }

    /// Baca paling banyak `len` byte mulai dari `offset` (kurang dari `len`
    /// di akhir file).
    pub async fn read_range(&self, path: &str, offset: u64, len: u64) -> Result<Vec<u8>> {
        let mut r = self.open_read_at(path, offset).await?;
        let mut out = Vec::with_capacity(len.min(16 << 20) as usize);
        (&mut r)
            .take(len)
            .read_to_end(&mut out)
            .await
            .with_context(|| format!("failed to read {path}"))?;
        Ok(out)
    }

    /// Reader berurutan mulai dari `offset` (untuk scan file besar).
    pub async fn reader_at(&self, path: &str, offset: u64) -> Result<Reader> {
        self.open_read_at(path, offset).await
    }

    /// Tulis ulang isi file (truncate). File yang sudah ada mempertahankan
    /// permission-nya.
    pub async fn write_all(&self, path: &str, data: &[u8]) -> Result<()> {
        let mut w = self.open_write(path, None).await?;
        w.write_all(data)
            .await
            .with_context(|| format!("failed to write {path}"))?;
        w.shutdown()
            .await
            .with_context(|| format!("failed to close {path}"))
    }

    /// Buka untuk dibaca, mulai dari byte `offset`.
    pub(crate) async fn open_read_at(&self, path: &str, offset: u64) -> Result<Reader> {
        let ctx = || format!("failed to read {path}");
        Ok(match self {
            Fs::Local => {
                let mut f = tokio::fs::File::open(path).await.with_context(ctx)?;
                if offset > 0 {
                    f.seek(std::io::SeekFrom::Start(offset))
                        .await
                        .with_context(ctx)?;
                }
                Box::pin(f)
            }
            Fs::Remote(s) => {
                let mut f = s.open(path).await.with_context(ctx)?;
                if offset > 0 {
                    f.seek(std::io::SeekFrom::Start(offset))
                        .await
                        .with_context(ctx)?;
                }
                Box::pin(f)
            }
        })
    }

    /// Buka untuk ditulis: `None` = buat baru/kosongkan, `Some(off)` =
    /// lanjutkan file yang ada mulai byte `off`.
    async fn open_write(&self, path: &str, offset: Option<u64>) -> Result<Writer> {
        let ctx = || format!("failed to write {path}");
        Ok(match (self, offset) {
            (Fs::Local, None) => Box::pin(tokio::fs::File::create(path).await.with_context(ctx)?),
            (Fs::Local, Some(off)) => {
                let mut f = tokio::fs::OpenOptions::new()
                    .write(true)
                    .open(path)
                    .await
                    .with_context(ctx)?;
                f.seek(std::io::SeekFrom::Start(off))
                    .await
                    .with_context(ctx)?;
                Box::pin(f)
            }
            (Fs::Remote(s), None) => Box::pin(s.create(path).await.with_context(ctx)?),
            (Fs::Remote(s), Some(off)) => {
                let mut f = s
                    .open_with_flags(path, OpenFlags::WRITE)
                    .await
                    .with_context(ctx)?;
                f.seek(std::io::SeekFrom::Start(off))
                    .await
                    .with_context(ctx)?;
                Box::pin(f)
            }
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

/// "10 MB" (untuk pesan error).
fn human(n: u64) -> String {
    if n >= 1024 * 1024 {
        format!("{} MB", n / (1024 * 1024))
    } else {
        format!("{} KB", n / 1024)
    }
}

/// Heuristik file biner: ada byte NUL di 8 KiB pertama.
pub fn is_binary(data: &[u8]) -> bool {
    data.iter().take(8192).any(|&b| b == 0)
}

/// Progress transfer yang bisa dibaca UI kapan saja.
#[derive(Default)]
pub struct Progress {
    pub total_bytes: AtomicU64,
    pub done_bytes: AtomicU64,
    /// Bagian `done_bytes` yang sudah ada di tujuan (resume), tidak ikut
    /// dihitung untuk kecepatan.
    pub skipped_bytes: AtomicU64,
    pub total_files: AtomicU64,
    pub done_files: AtomicU64,
    pub cancelled: AtomicBool,
    /// Nama file yang sedang disalin (bisa beberapa, transfer paralel).
    pub current: std::sync::Mutex<Vec<String>>,
    /// Verifikasi checksum setelah resume (M44): sedang berjalan, dan byte
    /// yang sudah di-hash dari total (kedua sisi).
    pub verifying: AtomicBool,
    pub verify_total: AtomicU64,
    pub verify_done: AtomicU64,
}

impl Progress {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Salinan daftar file yang sedang aktif.
    pub fn active_files(&self) -> Vec<String> {
        self.current.lock().map(|v| v.clone()).unwrap_or_default()
    }

    fn begin_file(&self, name: &str) {
        if let Ok(mut v) = self.current.lock() {
            v.push(name.to_string());
        }
    }

    /// File yang sedang diverifikasi tampil di tempat yang sama (M44).
    pub(crate) fn begin_verify(&self, name: &str) {
        self.begin_file(name);
    }

    pub(crate) fn end_verify(&self, name: &str) {
        self.end_file(name);
    }

    fn end_file(&self, name: &str) {
        if let Ok(mut v) = self.current.lock()
            && let Some(i) = v.iter().position(|n| n == name)
        {
            v.remove(i);
        }
    }
}

/// Perlakuan terhadap file yang sudah ada di tujuan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CopyMode {
    /// Timpa dari awal.
    #[default]
    Overwrite,
    /// Lanjutkan file tujuan yang lebih kecil dari sumber; lewati yang
    /// ukurannya sudah sama. Yang lebih besar ditimpa.
    Resume,
}

/// File yang dilanjutkan (resume) atau dilewati karena ukurannya sudah sama:
/// isinya perlu diverifikasi dengan checksum (M44).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckPair {
    pub src: String,
    pub dst: String,
    pub size: u64,
}

/// Hasil [`copy`].
#[derive(Debug, Default)]
pub struct CopyReport {
    /// Kosong untuk [`CopyMode::Overwrite`].
    pub to_verify: Vec<CheckPair>,
}

/// Jumlah file yang disalin bersamaan.
pub const PARALLEL: usize = 4;

/// Item sumber transfer.
#[derive(Debug, Clone)]
pub struct Item {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

const BUF: usize = 256 * 1024;

/// Salin `items` dari `src` ke direktori `dst_dir` di `dst`. Direktori
/// disalin rekursif, hingga [`PARALLEL`] file sekaligus. File yang gagal atau
/// dibatalkan dibiarkan apa adanya (parsial) sehingga bisa dilanjutkan
/// dengan [`CopyMode::Resume`].
pub async fn copy(
    src: &Fs,
    dst: &Fs,
    items: &[Item],
    dst_dir: &str,
    progress: &Progress,
    mode: CopyMode,
) -> Result<CopyReport> {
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
                bail!("canceled");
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

    // Tentukan offset tiap file (resume), lalu salin paralel.
    let mut plan: Vec<(String, String, Option<u64>)> = Vec::with_capacity(files.len());
    let mut report = CopyReport::default();
    for (s, d, size) in files {
        let offset = match mode {
            CopyMode::Overwrite => None,
            CopyMode::Resume => match dst.file_size(&d).await {
                Some(have) if have == size => {
                    progress.done_bytes.fetch_add(size, Ordering::Relaxed);
                    progress.skipped_bytes.fetch_add(size, Ordering::Relaxed);
                    progress.done_files.fetch_add(1, Ordering::Relaxed);
                    // Ukuran sama belum tentu isinya sama: diverifikasi.
                    report.to_verify.push(CheckPair {
                        src: s,
                        dst: d,
                        size,
                    });
                    continue;
                }
                Some(have) if have > 0 && have < size => Some(have),
                _ => None,
            },
        };
        if offset.is_some() {
            report.to_verify.push(CheckPair {
                src: s.clone(),
                dst: d.clone(),
                size,
            });
        }
        plan.push((s, d, offset));
    }
    futures::stream::iter(plan.into_iter().map(Ok::<_, anyhow::Error>))
        .try_for_each_concurrent(PARALLEL, |(s, d, off)| async move {
            let name = file_name(&s).to_string();
            progress.begin_file(&name);
            let r = copy_one(src, dst, &s, &d, off, progress).await;
            progress.end_file(&name);
            r
        })
        .await?;
    Ok(report)
}

async fn copy_one(
    src: &Fs,
    dst: &Fs,
    s: &str,
    d: &str,
    offset: Option<u64>,
    progress: &Progress,
) -> Result<()> {
    if progress.is_cancelled() {
        bail!("canceled");
    }
    let start = offset.unwrap_or(0);
    let mut r = src.open_read_at(s, start).await?;
    let mut w = dst.open_write(d, offset).await?;
    progress.done_bytes.fetch_add(start, Ordering::Relaxed);
    progress.skipped_bytes.fetch_add(start, Ordering::Relaxed);
    let mut buf = vec![0u8; BUF];
    loop {
        if progress.is_cancelled() {
            let _ = w.shutdown().await;
            bail!("canceled");
        }
        let n = r
            .read(&mut buf)
            .await
            .with_context(|| format!("failed to read {s}"))?;
        if n == 0 {
            break;
        }
        w.write_all(&buf[..n])
            .await
            .with_context(|| format!("failed to write {d}"))?;
        progress.done_bytes.fetch_add(n as u64, Ordering::Relaxed);
    }
    w.shutdown()
        .await
        .with_context(|| format!("failed to close {d}"))?;
    progress.done_files.fetch_add(1, Ordering::Relaxed);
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
        copy(&fs, &fs, &items, &dst, &p, CopyMode::Overwrite)
            .await
            .unwrap();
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
            copy(
                &Fs::Local,
                &Fs::Local,
                &items,
                &format!("{root}/out"),
                &p,
                CopyMode::Overwrite
            )
            .await
            .is_err()
        );
    }

    fn data(n: usize, seed: u8) -> Vec<u8> {
        (0..n)
            .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
            .collect()
    }

    #[tokio::test]
    async fn parallel_copy_many_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let src = join(root, "many");
        std::fs::create_dir_all(format!("{src}/sub")).unwrap();
        let mut total = 0u64;
        for i in 0..40usize {
            let n = (i * 7919) % 200_000 + i;
            total += n as u64;
            let sub = if i % 3 == 0 { "sub/" } else { "" };
            std::fs::write(format!("{src}/{sub}f{i}"), data(n, i as u8)).unwrap();
        }
        let out = join(root, "out");
        std::fs::create_dir(&out).unwrap();
        let p = Progress::default();
        let items = vec![Item {
            path: src.clone(),
            is_dir: true,
            size: 0,
        }];
        copy(
            &Fs::Local,
            &Fs::Local,
            &items,
            &out,
            &p,
            CopyMode::Overwrite,
        )
        .await
        .unwrap();
        for i in 0..40usize {
            let n = (i * 7919) % 200_000 + i;
            let sub = if i % 3 == 0 { "sub/" } else { "" };
            assert_eq!(
                std::fs::read(format!("{out}/many/{sub}f{i}")).unwrap(),
                data(n, i as u8)
            );
        }
        assert_eq!(p.done_bytes.load(Ordering::Relaxed), total);
        assert_eq!(p.done_files.load(Ordering::Relaxed), 40);
        assert!(p.active_files().is_empty());
    }

    #[tokio::test]
    async fn resume_continues_skips_and_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let (src, out) = (join(root, "src"), join(root, "out"));
        std::fs::create_dir(&src).unwrap();
        std::fs::create_dir(&out).unwrap();
        let big = data(300_000, 1);
        let done = data(5_000, 2);
        let small = data(1_000, 3);
        std::fs::write(format!("{src}/big"), &big).unwrap();
        std::fs::write(format!("{src}/done"), &done).unwrap();
        std::fs::write(format!("{src}/small"), &small).unwrap();
        // Parsial, sudah lengkap, dan lebih besar dari sumber.
        std::fs::write(format!("{out}/big"), &big[..100_000]).unwrap();
        std::fs::write(format!("{out}/done"), &done).unwrap();
        std::fs::write(format!("{out}/small"), data(9_000, 9)).unwrap();
        let before = std::fs::metadata(format!("{out}/done"))
            .unwrap()
            .modified()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));

        let items: Vec<Item> = ["big", "done", "small"]
            .iter()
            .map(|n| Item {
                path: format!("{src}/{n}"),
                is_dir: false,
                size: std::fs::metadata(format!("{src}/{n}")).unwrap().len(),
            })
            .collect();
        let p = Progress::default();
        copy(&Fs::Local, &Fs::Local, &items, &out, &p, CopyMode::Resume)
            .await
            .unwrap();
        assert_eq!(std::fs::read(format!("{out}/big")).unwrap(), big);
        assert_eq!(std::fs::read(format!("{out}/done")).unwrap(), done);
        assert_eq!(std::fs::read(format!("{out}/small")).unwrap(), small);
        let after = std::fs::metadata(format!("{out}/done"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(before, after, "file lengkap tidak disentuh");
        assert_eq!(p.done_bytes.load(Ordering::Relaxed), 306_000);
        assert_eq!(p.skipped_bytes.load(Ordering::Relaxed), 105_000);
        assert_eq!(p.done_files.load(Ordering::Relaxed), 3);

        // Overwrite tetap menimpa dari awal.
        std::fs::write(format!("{out}/big"), b"rusak").unwrap();
        let p = Progress::default();
        copy(
            &Fs::Local,
            &Fs::Local,
            &items[..1],
            &out,
            &p,
            CopyMode::Overwrite,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(format!("{out}/big")).unwrap(), big);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_chmod() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let f = format!("{}/x", dir.path().to_str().unwrap());
        std::fs::write(&f, b"1").unwrap();
        Fs::Local.chmod(&f, 0o100600).await.unwrap();
        let mode = std::fs::metadata(&f).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o600);
        assert_eq!(Fs::Local.file_size(&f).await, Some(1));
        assert_eq!(
            Fs::Local.file_size(dir.path().to_str().unwrap()).await,
            None
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn chmod_tree_recursive_split_modes_and_skips_links() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("site");
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/b/f.txt"), b"1").unwrap();
        std::fs::write(root.join("top.txt"), b"1").unwrap();
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, b"1").unwrap();
        std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        let mode =
            |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o7777;
        let r = root.to_str().unwrap();
        // Tanpa -R: hanya folder itu sendiri.
        assert_eq!(
            Fs::Local
                .chmod_tree(r, true, false, (0o700, 0o600))
                .await
                .unwrap(),
            1
        );
        assert_eq!(mode(&root), 0o700);
        let top_before = mode(&root.join("top.txt"));
        Fs::Local
            .chmod_tree(r, true, false, (0o700, 0o600))
            .await
            .unwrap();
        assert_eq!(
            mode(&root.join("top.txt")),
            top_before,
            "isi tidak tersentuh"
        );
        // -R dengan mode tanpa x di folder tetap sampai ke isi terdalam.
        let n = Fs::Local
            .chmod_tree(r, true, true, (0o750, 0o640))
            .await
            .unwrap();
        assert_eq!(n, 5);
        assert_eq!(mode(&root), 0o750);
        assert_eq!(mode(&root.join("a/b")), 0o750);
        assert_eq!(mode(&root.join("a/b/f.txt")), 0o640);
        assert_eq!(mode(&root.join("top.txt")), 0o640);
        assert_eq!(mode(&outside), 0o600, "symlink tidak diikuti");
        // Mode folder tanpa x: isi dibaca lebih dulu, jadi tetap berhasil.
        assert_eq!(
            Fs::Local
                .chmod_tree(r, true, true, (0o600, 0o600))
                .await
                .unwrap(),
            5
        );
        Fs::Local.chmod(r, 0o700).await.unwrap();
        Fs::Local
            .chmod(root.join("a").to_str().unwrap(), 0o700)
            .await
            .unwrap();
        Fs::Local
            .chmod(root.join("a/b").to_str().unwrap(), 0o700)
            .await
            .unwrap();
        assert_eq!(mode(&root.join("a/b/f.txt")), 0o600);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_chown_to_self_is_ok() {
        use std::os::unix::fs::MetadataExt;
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("x");
        std::fs::write(&f, b"1").unwrap();
        let m = std::fs::metadata(&f).unwrap();
        let p = f.to_str().unwrap();
        Fs::Local.chown(p, None, Some(m.gid())).await.unwrap();
        let n = Fs::Local
            .chown_tree(
                dir.path().to_str().unwrap(),
                true,
                true,
                (Some(m.uid()), None),
            )
            .await
            .unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn err_text_dedups_sftp_status() {
        use russh_sftp::protocol::{Status, StatusCode};
        let st = |msg: &str| {
            anyhow::Error::new(russh_sftp::client::error::Error::Status(Status {
                id: 0,
                status_code: StatusCode::PermissionDenied,
                error_message: msg.into(),
                language_tag: String::new(),
            }))
            .context("failed to change owner of /x")
        };
        let code = StatusCode::PermissionDenied.to_string();
        assert_eq!(
            err_text(&st(&code)),
            format!("failed to change owner of /x: {code}")
        );
        assert_eq!(
            err_text(&st("")),
            format!("failed to change owner of /x: {code}")
        );
        assert_eq!(
            err_text(&st("quota")),
            "failed to change owner of /x: quota"
        );
        let plain = anyhow::anyhow!("inner").context("outer");
        assert_eq!(err_text(&plain), format!("{plain:#}"));
    }

    #[tokio::test]
    async fn read_range_reads_slice() {
        let dir = tempfile::tempdir().unwrap();
        let f = format!("{}/r", dir.path().to_str().unwrap());
        std::fs::write(&f, b"0123456789").unwrap();
        assert_eq!(Fs::Local.read_range(&f, 3, 4).await.unwrap(), b"3456");
        assert_eq!(Fs::Local.read_range(&f, 8, 10).await.unwrap(), b"89");
        assert!(Fs::Local.read_range(&f, 20, 4).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn read_write_all_and_sig() {
        let dir = tempfile::tempdir().unwrap();
        let f = format!("{}/c.conf", dir.path().to_str().unwrap());
        let fs = Fs::Local;
        fs.write_all(&f, b"lama\n").await.unwrap();
        let sig = fs.stat_sig(&f).await.unwrap();
        assert_eq!(fs.read_all(&f, 100).await.unwrap(), b"lama\n");
        assert!(fs.read_all(&f, 3).await.is_err());
        fs.write_all(&f, b"baru sekali\n").await.unwrap();
        assert_ne!(fs.stat_sig(&f).await.unwrap(), sig);
        assert!(is_binary(b"ab\0c"));
        assert!(!is_binary("teks biasa ✓".as_bytes()));
    }
}
