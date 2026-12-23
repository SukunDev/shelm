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
        self.history_start(id);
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
                Job::View {
                    generation,
                    fs,
                    path,
                    size,
                    hex,
                    cancel,
                    req,
                } => {
                    let src = (fs, path, size, hex);
                    match run_view_job(pane, tx.clone(), generation, src, cancel, req).await {
                        Some(ev) => ev,
                        None => return,
                    }
                }
                Job::FetchView { fs, path, name }
                    if fs
                        .file_size(&path)
                        .await
                        .is_some_and(|n| n > crate::viewer::VIEW_LIMIT) =>
                {
                    // File besar: cukup baca awalnya untuk menentukan teks / biner.
                    let size = fs.file_size(&path).await.unwrap_or(0);
                    let result = match fs.read_range(&path, 0, 8192).await {
                        Ok(head) => Ok(Box::new(crate::viewer::Viewer::paged(
                            name,
                            size,
                            files::is_binary(&head),
                            fs,
                            path,
                        ))),
                        Err(e) => Err(format!("Failed to open file: {}", files::err_text(&e))),
                    };
                    SftpEvent::ViewReady(result)
                }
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
                        Err(e) => Err(format!(
                            "Failed to open file: {}",
                            shelm_ssh::files::err_text(&e)
                        )),
                    };
                    SftpEvent::ViewReady(result)
                }
                Job::List { side, fs, path } => {
                    let result = fs
                        .list(&path)
                        .await
                        .map_err(|e| shelm_ssh::files::err_text(&e));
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
                            .map_err(|e| {
                                format!(
                                    "Failed to create directory: {}",
                                    shelm_ssh::files::err_text(&e)
                                )
                            }),
                        Op::Rename(a, b) => fs
                            .rename(&a, &b)
                            .await
                            .map(|_| "Renamed".to_string())
                            .map_err(|e| {
                                format!("Failed to rename: {}", shelm_ssh::files::err_text(&e))
                            }),
                        Op::Chmod(items, spec) => {
                            let mut r = Ok(0);
                            for it in &items {
                                let modes = (spec.dir, spec.file);
                                match fs
                                    .chmod_tree(&it.path, it.is_dir, spec.recursive, modes)
                                    .await
                                {
                                    Ok(n) => r = r.map(|t| t + n),
                                    Err(e) => {
                                        r = Err(format!(
                                            "Failed to change permissions: {}",
                                            shelm_ssh::files::err_text(&e)
                                        ));
                                        break;
                                    }
                                }
                            }
                            r.map(|n| {
                                format!("Permissions changed ({})", crate::plural(n, "item", ""))
                            })
                        }
                        Op::Chown { items, spec, conn } => 'chown: {
                            let conn = conn.as_deref();
                            let mut ids = (None, None);
                            for (slot, id, group) in [
                                (&mut ids.0, &spec.user, false),
                                (&mut ids.1, &spec.group, true),
                            ] {
                                if let Some(id) = id {
                                    match resolve_id(id, group, conn).await {
                                        Ok(n) => *slot = Some(n),
                                        Err(e) => break 'chown Err(e),
                                    }
                                }
                            }
                            let mut r = Ok(0);
                            for it in &items {
                                match fs
                                    .chown_tree(&it.path, it.is_dir, spec.recursive, ids)
                                    .await
                                {
                                    Ok(n) => r = r.map(|t| t + n),
                                    Err(e) => {
                                        r = Err(format!(
                                            "Failed to change owner: {}",
                                            shelm_ssh::files::err_text(&e)
                                        ));
                                        break;
                                    }
                                }
                            }
                            r.map(|n| format!("Owner changed ({})", crate::plural(n, "item", "")))
                        }
                        Op::Delete(items) => {
                            let mut r = Ok(());
                            for it in &items {
                                if let Err(e) = fs.remove(&it.path, it.is_dir).await {
                                    r = Err(format!(
                                        "Failed to delete \"{}\": {}",
                                        name(&it.path),
                                        shelm_ssh::files::err_text(&e)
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
                    conn,
                } => {
                    let result =
                        match files::copy(&src, &dst, &items, &dst_dir, &progress, mode).await {
                            Err(e) => Err(shelm_ssh::files::err_text(&e)),
                            Ok(r) if r.to_verify.is_empty() => Ok(None),
                            // Resume: bandingkan checksum file yang dilanjutkan.
                            Ok(r) => Ok(Some(
                                shelm_ssh::verify::verify(
                                    verify_side(&src, &conn),
                                    verify_side(&dst, &conn),
                                    &r.to_verify,
                                    &progress,
                                )
                                .await,
                            )),
                        };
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
                        let base = crate::plural(files as usize, "file", "");
                        match result {
                            Ok(None) => {
                                t.state = TransferState::Done { verified: 0 };
                                flash = Some((format!("Transfer complete: {base}"), false));
                            }
                            // M44: checksum beda = gagal, dengan opsi salin ulang.
                            Ok(Some(r)) if !r.mismatched.is_empty() => {
                                let what = name_and_more(
                                    r.mismatched.iter().map(|c| c.dst.as_str()).collect(),
                                );
                                // File lain yang tidak bisa diperiksa tetap disebut.
                                let also = match r.unverified.len() {
                                    0 => String::new(),
                                    n => format!(" · {n} not verified"),
                                };
                                t.state = TransferState::Failed(format!(
                                    "checksum mismatch: {what}{also}"
                                ));
                                t.retry = r.mismatched;
                                flash = Some((
                                    format!(
                                        "Checksum mismatch: {what}{also} · press T to copy again from the start"
                                    ),
                                    true,
                                ));
                            }
                            // Tidak bisa diverifikasi: bukan sukses.
                            Ok(Some(r)) if !r.unverified.is_empty() => {
                                let reason = r.unverified[0].1.clone();
                                let n = r.unverified.len();
                                flash = Some((
                                    format!(
                                        "Transfer finished · {} not verified: {reason}",
                                        crate::plural(n, "resumed file", "")
                                    ),
                                    true,
                                ));
                                t.state = TransferState::Unverified {
                                    verified: r.verified,
                                    count: n,
                                    reason,
                                };
                            }
                            Ok(Some(r)) => {
                                t.state = TransferState::Done {
                                    verified: r.verified,
                                };
                                flash = Some((
                                    format!(
                                        "Transfer complete: {base} · {} verified",
                                        crate::plural(r.verified, "resumed file", "")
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
                    Ok(mut vw) => {
                        jobs.extend(viewer_jobs(&mut vw));
                        v.viewer = Some(vw);
                        opened = true;
                    }
                    Err(e) => flash = Some((e, true)),
                },
                SftpEvent::ViewChunk {
                    generation,
                    chunk,
                    data,
                } => {
                    if let Some(vw) = v.viewer.as_mut().filter(|w| w.generation == generation) {
                        vw.on_chunk(chunk, data);
                        jobs.extend(viewer_jobs(vw));
                    }
                }
                SftpEvent::ViewIndex {
                    generation,
                    step,
                    indexed,
                    done,
                } => {
                    if let Some(vw) = v.viewer.as_mut().filter(|w| w.generation == generation) {
                        vw.on_index(step, indexed, done);
                        jobs.extend(viewer_jobs(vw));
                    }
                }
                SftpEvent::ViewFound { generation, line } => {
                    if let Some(vw) = v.viewer.as_mut().filter(|w| w.generation == generation) {
                        vw.on_found(line);
                        jobs.extend(viewer_jobs(vw));
                    }
                }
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
        /// Koneksi untuk hash di server saat verifikasi resume (M44).
        conn: Arc<Connection>,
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
    /// I/O viewer paged (M35).
    View {
        generation: u64,
        fs: Fs,
        path: String,
        size: u64,
        hex: bool,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        req: crate::viewer::ViewReq,
    },
}

/// Job untuk I/O yang diminta viewer paged.
pub(crate) fn viewer_jobs(vw: &mut crate::viewer::Viewer) -> Vec<Job> {
    let reqs = vw.take_requests();
    let Some((fs, path, cancel, hex)) = vw.source() else {
        return Vec::new();
    };
    reqs.into_iter()
        .map(|req| Job::View {
            generation: vw.generation,
            fs: fs.clone(),
            path: path.clone(),
            size: vw.size,
            hex,
            cancel: cancel.clone(),
            req,
        })
        .collect()
}

/// Jalankan satu I/O viewer paged; indeks mengirim progres bertahap.
async fn run_view_job(
    pane: PaneId,
    tx: tokio::sync::mpsc::Sender<AppEvent>,
    generation: u64,
    (fs, path, size, hex): (Fs, String, u64, bool),
    cancel: Arc<std::sync::atomic::AtomicBool>,
    req: crate::viewer::ViewReq,
) -> Option<SftpEvent> {
    use crate::viewer::{CHUNK, Scanner, ViewReq, index_chunk};
    use tokio::io::AsyncReadExt;
    let stopped = || cancel.load(Ordering::Relaxed);
    match req {
        ViewReq::Chunk(c) => {
            let data = fs
                .read_range(&path, c * CHUNK, CHUNK)
                .await
                .map_err(|e| format!("Failed to read file: {}", files::err_text(&e)));
            Some(SftpEvent::ViewChunk {
                generation,
                chunk: c,
                data,
            })
        }
        ViewReq::Index => {
            let mut r = match fs.reader_at(&path, 0).await {
                Ok(r) => r,
                Err(e) => {
                    return Some(SftpEvent::ViewChunk {
                        generation,
                        chunk: 0,
                        data: Err(format!("Failed to read file: {}", files::err_text(&e))),
                    });
                }
            };
            let mut buf = vec![0u8; CHUNK as usize];
            let (mut off, mut lines) = (0u64, 1usize);
            let mut step = crate::viewer::IndexStep::default();
            let mut last_sent = Instant::now();
            loop {
                if stopped() {
                    return None;
                }
                let n: usize = r.read(&mut buf).await.unwrap_or_default();
                let s = index_chunk(&buf[..n], off, lines, size);
                lines = s.lines;
                step.checkpoints.extend(s.checkpoints);
                step.lines = lines;
                off += n as u64;
                let done = n == 0 || off >= size;
                // Progres dikirim tiap ±0,5 detik agar UI tidak dibanjiri.
                if done || last_sent.elapsed() >= std::time::Duration::from_millis(500) {
                    let ev = SftpEvent::ViewIndex {
                        generation,
                        step: std::mem::take(&mut step),
                        indexed: off,
                        done,
                    };
                    if done {
                        return Some(ev);
                    }
                    let _ = tx.send(AppEvent::Sftp(pane, ev)).await;
                    last_sent = Instant::now();
                    step.lines = lines;
                }
            }
        }
        ViewReq::Search {
            query,
            from,
            forward,
        } => {
            let mut r = fs.reader_at(&path, 0).await.ok()?;
            let mut scan = Scanner::new(&query, hex, from);
            let mut buf = vec![0u8; CHUNK as usize];
            loop {
                if stopped() {
                    return None;
                }
                let n = r.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                scan.feed(&buf[..n]);
            }
            Some(SftpEvent::ViewFound {
                generation,
                line: scan.result(forward),
            })
        }
    }
}

/// Sisi verifikasi: sisi remote boleh menjalankan perintah hash di server.
fn verify_side<'a>(fs: &'a Fs, conn: &'a Connection) -> shelm_ssh::verify::Side<'a> {
    shelm_ssh::verify::Side {
        conn: matches!(fs, Fs::Remote(_)).then_some(conn),
        fs,
    }
}

pub(crate) enum Op {
    Mkdir(String),
    Rename(String, String),
    Delete(Vec<Item>),
    Chmod(Vec<Item>, ChmodSpec),
    Chown {
        items: Vec<Item>,
        spec: ChownSpec,
        /// Untuk mencari id dari nama di server; `None` = panel lokal.
        conn: Option<Arc<Connection>>,
    },
}

/// Ubah nama user/grup menjadi id numerik, di server (lewat exec) atau di
/// mesin lokal. Nama sudah divalidasi `parse_chown`, jadi aman di perintah.
async fn resolve_id(id: &OwnerId, group: bool, conn: Option<&Connection>) -> Result<u32, String> {
    let name = match id {
        OwnerId::Num(n) => return Ok(*n),
        OwnerId::Name(n) => n,
    };
    let cmd = if group {
        format!("getent group {name}")
    } else {
        format!("id -u {name}")
    };
    let out = match conn {
        Some(c) => {
            let buf = Arc::new(std::sync::Mutex::new(Vec::new()));
            match shelm_ssh::exec::exec(c, &cmd, buf.clone()).await {
                Ok(Some(0)) => String::from_utf8_lossy(&buf.lock().unwrap()).into_owned(),
                Ok(_) => String::new(),
                Err(e) => {
                    return Err(format!(
                        "Failed to look up \"{name}\": {}",
                        shelm_ssh::files::err_text(&e)
                    ));
                }
            }
        }
        None => {
            let mut parts = cmd.split(' ');
            let prog = parts.next().unwrap_or_default();
            match tokio::process::Command::new(prog)
                .args(parts)
                .output()
                .await
            {
                Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
                _ => String::new(),
            }
        }
    };
    // `id -u` → "1000"; `getent group` → "nama:x:1000:anggota".
    let field = if group {
        out.trim().split(':').nth(2).unwrap_or("")
    } else {
        out.trim()
    };
    field.trim().parse().map_err(|_| {
        let what = if group { "group" } else { "user" };
        let num = if group { "GID" } else { "UID" };
        let place = if conn.is_some() {
            "on the server"
        } else {
            "on this machine"
        };
        format!("No {what} \"{name}\" {place}; try a numeric {num}")
    })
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
    let dst_dir = v.panels[1 - v.active].cwd.clone();
    start_copy_to(v, v.active, items, dst_dir, mode, jobs);
}

/// Salin `items` dari panel `a` ke folder `dst_dir` di panel seberang.
pub(super) fn start_copy_to(
    v: &mut SftpView,
    a: usize,
    items: Vec<Item>,
    dst_dir: String,
    mode: CopyMode,
    jobs: &mut Vec<Job>,
) {
    let b = 1 - a;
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
        retry: Vec::new(),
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
        conn: v.conn.clone(),
    });
}

/// `a.bin` atau `a.bin +2` dari daftar path (format sama dengan baris
/// transfer yang berjalan).
pub(super) fn name_and_more(paths: Vec<&str>) -> String {
    let first = paths
        .first()
        .map(|p| p.rsplit('/').next().unwrap_or(p))
        .unwrap_or_default();
    match paths.len() {
        0 | 1 => first.to_string(),
        n => format!("{first} +{}", n - 1),
    }
}

#[cfg(test)]
mod m44_tests {
    #[test]
    fn name_and_more_format() {
        assert_eq!(super::name_and_more(vec!["/a/x.bin"]), "x.bin");
        assert_eq!(
            super::name_and_more(vec!["/a/x.bin", "/b/y", "/c/z"]),
            "x.bin +2"
        );
        assert_eq!(super::name_and_more(vec![]), "");
    }
}
