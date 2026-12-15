//! Edit file dari panel SFTP di `$VISUAL` / `$EDITOR` (M10).
//!
//! File remote diunduh ke direktori sementara (0700) dengan nama aslinya,
//! editor dijalankan dengan layar penuh, lalu perubahan diunggah kembali bila
//! file di server tidak berubah sejak dibuka. Bila gagal atau bentrok,
//! salinan lokal tidak dihapus.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitStatus;

use shelm_ssh::files::{self, Fs};
use tempfile::TempDir;

use crate::layout::PaneId;

/// Batas ukuran file yang boleh diedit.
pub(crate) const EDIT_LIMIT: u64 = 10 * 1024 * 1024;

pub(crate) struct EditJob {
    pub pane: PaneId,
    pub side: usize,
    pub fs: Fs,
    /// Path di server; `None` = file lokal yang diedit di tempat.
    pub remote: Option<String>,
    pub dir: Option<TempDir>,
    /// File yang dibuka editor.
    pub local: PathBuf,
    pub original: Vec<u8>,
    /// `(ukuran, mtime)` saat dibuka.
    pub sig: (u64, Option<u64>),
}

impl EditJob {
    pub fn name(&self) -> String {
        self.local
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Pertahankan salinan lokal (tidak dihapus saat job di-drop); kembalikan
    /// path-nya untuk ditampilkan.
    pub fn keep_copy(mut self) -> String {
        if let Some(dir) = self.dir.take() {
            let _ = dir.keep();
        }
        self.local.display().to_string()
    }
}

pub(crate) enum PushOutcome {
    Saved { side: usize, name: String },
    Conflict(Box<EditJob>),
    Failed(String, Box<EditJob>),
}

/// Perintah editor: `$VISUAL`, lalu `$EDITOR`, lalu `vi`.
pub(crate) fn editor_cmd_from(visual: Option<String>, editor: Option<String>) -> String {
    [visual, editor]
        .into_iter()
        .flatten()
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| "vi".into())
}

fn editor_cmd() -> String {
    editor_cmd_from(std::env::var("VISUAL").ok(), std::env::var("EDITOR").ok())
}

pub(crate) type EditorRun = Pin<Box<dyn Future<Output = std::io::Result<ExitStatus>> + Send>>;

/// Jalankan editor lewat `sh` supaya `EDITOR="code -w"` juga bisa.
pub(crate) fn spawn_editor(path: &Path) -> EditorRun {
    let mut cmd = tokio::process::Command::new("sh");
    cmd.arg("-c")
        .arg("exec $0 \"$1\"")
        .arg(editor_cmd())
        .arg(path);
    Box::pin(async move { cmd.status().await })
}

/// Siapkan file untuk diedit.
pub(crate) async fn fetch(
    pane: PaneId,
    side: usize,
    fs: Fs,
    path: String,
) -> Result<Box<EditJob>, String> {
    let err = |e: anyhow::Error| format!("{e:#}");
    let sig = fs.stat_sig(&path).await.map_err(err)?;
    if sig.0 > EDIT_LIMIT {
        return Err("File terlalu besar untuk diedit (maks 10 MB)".into());
    }
    let original = fs.read_all(&path, EDIT_LIMIT).await.map_err(err)?;
    if files::is_binary(&original) {
        return Err("File biner tidak bisa diedit".into());
    }
    let (remote, dir, local) = if fs.is_remote() {
        let dir = tempfile::Builder::new()
            .prefix("shelm-edit-")
            .tempdir()
            .map_err(|e| format!("gagal membuat direktori sementara: {e}"))?;
        let name = path
            .rsplit('/')
            .next()
            .filter(|n| !n.is_empty())
            .unwrap_or("file");
        let local = dir.path().join(name);
        tokio::fs::write(&local, &original)
            .await
            .map_err(|e| format!("gagal menulis salinan: {e}"))?;
        (Some(path), Some(dir), local)
    } else {
        (None, None, PathBuf::from(path))
    };
    Ok(Box::new(EditJob {
        pane,
        side,
        fs,
        remote,
        dir,
        local,
        original,
        sig,
    }))
}

/// Unggah hasil edit. Tanpa `force`, batal bila file di server berubah
/// sejak dibuka.
pub(crate) async fn push(job: Box<EditJob>, force: bool) -> PushOutcome {
    let Some(remote) = job.remote.clone() else {
        return PushOutcome::Saved {
            side: job.side,
            name: job.name(),
        };
    };
    let data = match tokio::fs::read(&job.local).await {
        Ok(d) => d,
        Err(e) => return PushOutcome::Failed(format!("gagal membaca salinan: {e}"), job),
    };
    if !force {
        match job.fs.stat_sig(&remote).await {
            Ok(now) if now != job.sig => return PushOutcome::Conflict(job),
            Ok(_) => {}
            Err(e) => return PushOutcome::Failed(format!("{e:#}"), job),
        }
    }
    match job.fs.write_all(&remote, &data).await {
        Ok(()) => PushOutcome::Saved {
            side: job.side,
            name: job.name(),
        },
        Err(e) => PushOutcome::Failed(format!("{e:#}"), job),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_preference() {
        let s = |v: &str| Some(v.to_string());
        assert_eq!(editor_cmd_from(s("hx"), s("nano")), "hx");
        assert_eq!(editor_cmd_from(s(" "), s("code -w")), "code -w");
        assert_eq!(editor_cmd_from(None, s("nano")), "nano");
        assert_eq!(editor_cmd_from(None, None), "vi");
    }

    #[tokio::test]
    async fn local_fetch_and_push() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.conf");
        std::fs::write(&f, b"x=1\n").unwrap();
        let path = f.to_str().unwrap().to_string();
        let job = fetch(1, 0, Fs::Local, path.clone()).await.unwrap();
        assert!(job.remote.is_none() && job.dir.is_none());
        assert_eq!(job.original, b"x=1\n");
        assert!(matches!(push(job, false).await, PushOutcome::Saved { .. }));

        std::fs::write(&f, b"a\0b").unwrap();
        assert!(fetch(1, 0, Fs::Local, path).await.is_err());
    }
}
