//! Job async pane SFTP (listing, operasi file, transfer) dan penanganan hasilnya.

use super::*;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use shelm_ssh::files::{self, CopyMode, Fs, Item, Progress};

use crate::app::App;
use crate::edit::{self, EditJob};
use crate::layout::PaneId;
use crate::reconnect::Resume;
use crate::session::AppEvent;
use crate::tabs::PaneState;

impl App {
    pub(crate) fn sftp_view_mut(&mut self, id: PaneId) -> Option<&mut SftpView> {
        match &mut self.pane_mut(id)?.state {
            PaneState::Sftp(v) => Some(v),
            _ => None,
        }
    }

    pub(crate) fn any_transfer_running(&self) -> bool {
        self.tabs
            .iter()
            .flat_map(|t| &t.panes)
            .any(|p| matches!(&p.state, PaneState::Sftp(v) if v.running()))
    }

    /// Dipanggil saat SFTP siap: muat kedua panel.
    pub(crate) fn on_sftp_ready(&mut self, id: PaneId, ready: SftpReady) {
        self.resume_followers(id, &ready.conn);
        let Some(p) = self
            .pane_mut(id)
            .filter(|p| !matches!(p.state, PaneState::Ended { .. }))
        else {
            // Pane sudah ditutup atau sambung ulang dibatalkan.
            self.discard_pending_for(id);
            let conn = ready.conn;
            if Arc::strong_count(&conn) == 1 {
                tokio::spawn(async move { shelm_ssh::disconnect(&conn).await });
            }
            return;
        };
        let label = format!("{}@{}", p.target.user, p.target.host);
        let mut view = SftpView::new(ready, label);
        // Sambung ulang: kembali ke direktori sebelumnya. Workspace: folder
        // yang tersimpan (pane ini mungkin memakai koneksi yang sudah hidup,
        // jadi tidak lewat `Resume`).
        let start = match p.state.lost().map(|l| &l.resume) {
            Some(Resume::Sftp(paths)) => Some(paths.clone()),
            _ => p.sftp_start.take(),
        };
        if let Some([local, remote]) = start {
            let home = |path: String, home: &str| match path.strip_prefix('~') {
                Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
                _ => path,
            };
            let local_home = view.panels[LOCAL].cwd.clone();
            let remote_home = view.remote_home.clone();
            for (side, path) in [(LOCAL, local), (REMOTE, remote)] {
                if path.is_empty() {
                    continue;
                }
                let base = if side == LOCAL {
                    &local_home
                } else {
                    &remote_home
                };
                view.panels[side].cwd = home(path, base);
            }
        }
        let jobs = (0..2)
            .map(|side| Job::List {
                side,
                fs: view.panels[side].fs.clone(),
                path: view.panels[side].cwd.clone(),
            })
            .collect::<Vec<_>>();
        p.state = PaneState::Sftp(Box::new(view));
        self.save_pending_for(id);
        for j in jobs {
            self.run_job(id, j);
        }
    }

    pub(crate) fn run_job(&self, pane: PaneId, job: Job) {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let ev = match job {
                Job::FetchEdit { side, fs, path } => {
                    SftpEvent::EditReady(edit::fetch(pane, side, fs, path).await)
                }
                Job::PushEdit { job, force } => SftpEvent::EditPushed(edit::push(job, force).await),
                Job::FetchView { fs, path, name } => {
                    let result = match fs.read_all(&path, crate::viewer::VIEW_LIMIT).await {
                        Ok(data) => {
                            let binary = files::is_binary(&data);
                            // Teks besar dipecah per baris di luar thread UI.
                            tokio::task::spawn_blocking(move || {
                                Box::new(crate::viewer::Viewer::new(name, data, binary))
                            })
                            .await
                            .map_err(|e| format!("Failed to open file: {e}"))
                        }
                        Err(e) => Err(format!("Failed to open file: {e:#}")),
                    };
                    SftpEvent::ViewReady(result)
                }
                Job::List { side, fs, path } => {
                    let result = fs.list(&path).await.map_err(|e| format!("{e:#}"));
                    SftpEvent::Listed { side, path, result }
                }
                Job::Op {
                    side,
                    fs,
                    op,
                    select,
                } => {
                    // Nama item yang gagal disebut, karena item sebelumnya
                    // mungkin sudah terhapus / berubah.
                    let name = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
                    let result = match op {
                        Op::Mkdir(p) => fs
                            .mkdir(&p)
                            .await
                            .map(|_| "Directory created".to_string())
                            .map_err(|e| format!("Failed to create directory: {e:#}")),
                        Op::Rename(a, b) => fs
                            .rename(&a, &b)
                            .await
                            .map(|_| "Renamed".to_string())
                            .map_err(|e| format!("Failed to rename: {e:#}")),
                        Op::Chmod(items, mode) => {
                            let mut r = Ok(());
                            for it in &items {
                                if let Err(e) = fs.chmod(&it.path, mode).await {
                                    r = Err(format!(
                                        "Failed to change permissions of \"{}\": {e:#}",
                                        name(&it.path)
                                    ));
                                    break;
                                }
                            }
                            r.map(|_| {
                                format!(
                                    "Permissions changed ({})",
                                    crate::plural(items.len(), "item", "")
                                )
                            })
                        }
                        Op::Delete(items) => {
                            let mut r = Ok(());
                            for it in &items {
                                if let Err(e) = fs.remove(&it.path, it.is_dir).await {
                                    r = Err(format!(
                                        "Failed to delete \"{}\": {e:#}",
                                        name(&it.path)
                                    ));
                                    break;
                                }
                            }
                            r.map(|_| format!("{} deleted", crate::plural(items.len(), "item", "")))
                        }
                    };
                    SftpEvent::OpDone {
                        side,
                        result,
                        select,
                    }
                }
                Job::Copy {
                    id,
                    src,
                    dst,
                    items,
                    dst_dir,
                    progress,
                    mode,
                } => {
                    let result = files::copy(&src, &dst, &items, &dst_dir, &progress, mode)
                        .await
                        .map_err(|e| format!("{e:#}"));
                    SftpEvent::TransferDone { id, result }
                }
            };
            let _ = tx.send(AppEvent::Sftp(pane, ev)).await;
        });
    }

    pub(crate) fn on_sftp_event(&mut self, id: PaneId, ev: SftpEvent) {
        let ev = match ev {
            SftpEvent::EditReady(r) => return self.on_edit_ready(r),
            SftpEvent::EditPushed(o) => return self.on_edit_pushed(id, o),
            ev => ev,
        };
        let mut jobs = Vec::new();
        let mut flash: Option<(String, bool)> = None;
        // Viewer terbuka: flash "Opening …" tidak relevan lagi.
        let mut opened = false;
        {
            let Some(v) = self.sftp_view_mut(id) else {
                return;
            };
            match ev {
                SftpEvent::Listed { side, path, result } => {
                    let show_hidden = v.show_hidden;
                    let p = &mut v.panels[side];
                    p.loading = false;
                    match result {
                        Ok(entries) => {
                            if p.cwd != path {
                                p.marked.clear();
                                p.filter.clear();
                                p.selected = 0;
                            }
                            p.cwd = path;
                            p.entries = entries;
                            p.error = None;
                            if let Some(name) = p.select_after.take() {
                                let rows = p.rows(show_hidden);
                                if let Some(pos) = rows.iter().position(
                                    |r| matches!(r, Row::Entry(i) if p.entries[*i].name == name),
                                ) {
                                    p.selected = pos;
                                }
                            }
                            p.marked.retain(|m| p.entries.iter().any(|e| &e.name == m));
                            let n = p.rows(show_hidden).len();
                            p.selected = p.selected.min(n.saturating_sub(1));
                        }
                        Err(e) => {
                            p.select_after = None;
                            p.error = Some(e);
                        }
                    }
                }
                SftpEvent::OpDone {
                    side,
                    result,
                    select,
                } => {
                    match result {
                        Ok(msg) => flash = Some((msg, false)),
                        Err(e) => flash = Some((e, true)),
                    }
                    let p = &mut v.panels[side];
                    p.marked.clear();
                    p.select_after = select;
                    jobs.push(Job::List {
                        side,
                        fs: p.fs.clone(),
                        path: p.cwd.clone(),
                    });
                }
                SftpEvent::TransferDone { id: tid, result } => {
                    if let Some(t) = v.transfers.iter_mut().find(|t| t.id == tid) {
                        t.finished = Some(Instant::now());
                        let files = t.progress.done_files.load(Ordering::Relaxed);
                        match result {
                            Ok(()) => {
                                t.state = TransferState::Done;
                                flash = Some((
                                    format!(
                                        "Transfer complete: {}",
                                        crate::plural(files as usize, "file", "")
                                    ),
                                    false,
                                ));
                            }
                            Err(e) => {
                                flash = Some((format!("Transfer failed: {e}"), true));
                                t.state = TransferState::Failed(e);
                            }
                        }
                        let (side, dir) = (t.dst_side, t.dst_dir.clone());
                        let p = &v.panels[side];
                        if p.cwd == dir {
                            jobs.push(Job::List {
                                side,
                                fs: p.fs.clone(),
                                path: dir,
                            });
                        }
                    }
                    // Simpan riwayat transfer secukupnya.
                    let done: Vec<u64> = v
                        .transfers
                        .iter()
                        .filter(|t| t.state != TransferState::Running)
                        .map(|t| t.id)
                        .collect();
                    if done.len() > 3 {
                        let drop: Vec<u64> = done[..done.len() - 3].to_vec();
                        v.transfers.retain(|t| !drop.contains(&t.id));
                    }
                }
                SftpEvent::ViewReady(r) => match r {
                    Ok(vw) => {
                        v.viewer = Some(vw);
                        opened = true;
                    }
                    Err(e) => flash = Some((e, true)),
                },
                SftpEvent::EditReady(_) | SftpEvent::EditPushed(_) => {}
            }
        }
        if opened {
            self.flash = None;
        }
        if let Some((m, e)) = flash {
            self.flash(m, e);
        }
        for j in jobs {
            self.run_job(id, j);
        }
    }
}

/// Aksi async yang dijalankan setelah borrow ke view dilepas.
pub(crate) enum Job {
    List {
        side: usize,
        fs: Fs,
        path: String,
    },
    Op {
        side: usize,
        fs: Fs,
        op: Op,
        select: Option<String>,
    },
    Copy {
        id: u64,
        src: Fs,
        dst: Fs,
        items: Vec<Item>,
        dst_dir: String,
        progress: Arc<Progress>,
        mode: CopyMode,
    },
    FetchEdit {
        side: usize,
        fs: Fs,
        path: String,
    },
    /// Baca file untuk viewer.
    FetchView {
        fs: Fs,
        path: String,
        name: String,
    },
    PushEdit {
        job: Box<EditJob>,
        force: bool,
    },
}

pub(crate) enum Op {
    Mkdir(String),
    Rename(String, String),
    Delete(Vec<Item>),
    Chmod(Vec<Item>, u32),
}

pub(super) fn open_dir(
    v: &mut SftpView,
    side: usize,
    path: String,
    select_after: Option<String>,
    jobs: &mut Vec<Job>,
) {
    let p = &mut v.panels[side];
    p.loading = true;
    p.select_after = select_after;
    jobs.push(Job::List {
        side,
        fs: p.fs.clone(),
        path,
    });
}

pub(super) fn start_copy(v: &mut SftpView, items: Vec<Item>, mode: CopyMode, jobs: &mut Vec<Job>) {
    let (a, b) = (v.active, 1 - v.active);
    let dst_dir = v.panels[b].cwd.clone();
    let progress = Arc::new(Progress::default());
    let id = v.next_tid;
    v.next_tid += 1;
    let upload = a == LOCAL;
    let what = if items.len() == 1 {
        items[0].path.rsplit('/').next().unwrap_or("").to_string()
    } else {
        crate::plural(items.len(), "item", "")
    };
    v.transfers.push(Transfer {
        id,
        upload,
        label: if mode == CopyMode::Resume {
            format!("{what} → {dst_dir} (resumed)")
        } else {
            format!("{what} → {dst_dir}")
        },
        progress: progress.clone(),
        started: Instant::now(),
        finished: None,
        state: TransferState::Running,
        dst_side: b,
        dst_dir: dst_dir.clone(),
    });
    v.panels[a].marked.clear();
    jobs.push(Job::Copy {
        id,
        src: v.panels[a].fs.clone(),
        dst: v.panels[b].fs.clone(),
        items,
        dst_dir,
        progress,
        mode,
    });
}
