//! Pane SFTP: browser dua panel (lokal | remote) ala Midnight Commander.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use shelm_ssh::Connection;
use shelm_ssh::files::{self, CopyMode, FileEntry, Fs, Item, Progress};

use crate::app::App;
use crate::edit::{self, EDIT_LIMIT, EditJob, PushOutcome};
use crate::layout::PaneId;
use crate::reconnect::Resume;
use crate::session::AppEvent;
use crate::tabs::PaneState;
use crate::textinput::LineInput;

pub const LOCAL: usize = 0;
pub const REMOTE: usize = 1;

pub struct Panel {
    pub fs: Fs,
    pub cwd: String,
    pub entries: Vec<FileEntry>,
    pub selected: usize,
    pub marked: BTreeSet<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub filter: String,
    /// Pilih entri ini setelah daftar dimuat (mis. dir asal saat naik).
    select_after: Option<String>,
}

/// Baris yang tampil di panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Up,
    Entry(usize),
}

impl Panel {
    fn new(fs: Fs, cwd: String) -> Self {
        Self {
            fs,
            cwd,
            entries: Vec::new(),
            selected: 0,
            marked: BTreeSet::new(),
            loading: true,
            error: None,
            filter: String::new(),
            select_after: None,
        }
    }

    pub fn rows(&self, show_hidden: bool) -> Vec<Row> {
        let mut rows = Vec::new();
        if self.cwd != "/" {
            rows.push(Row::Up);
        }
        let f = self.filter.to_lowercase();
        rows.extend(
            self.entries
                .iter()
                .enumerate()
                .filter(|(_, e)| show_hidden || !e.name.starts_with('.'))
                .filter(|(_, e)| f.is_empty() || e.name.to_lowercase().contains(&f))
                .map(|(i, _)| Row::Entry(i)),
        );
        rows
    }

    fn current(&self, show_hidden: bool) -> Option<Row> {
        self.rows(show_hidden).get(self.selected).copied()
    }

    fn item(&self, e: &FileEntry) -> Item {
        Item {
            path: files::join(&self.cwd, &e.name),
            is_dir: e.is_dir && !e.is_link,
            size: e.size,
        }
    }

    /// Item yang dioperasikan: yang ditandai, atau yang dipilih.
    fn targets(&self, show_hidden: bool) -> Vec<Item> {
        if !self.marked.is_empty() {
            return self
                .entries
                .iter()
                .filter(|e| self.marked.contains(&e.name))
                .map(|e| self.item(e))
                .collect();
        }
        match self.current(show_hidden) {
            Some(Row::Entry(i)) => vec![self.item(&self.entries[i])],
            _ => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferState {
    Running,
    Done,
    Failed(String),
}

pub struct Transfer {
    pub id: u64,
    pub upload: bool,
    pub label: String,
    pub progress: Arc<Progress>,
    pub started: Instant,
    pub finished: Option<Instant>,
    pub state: TransferState,
    dst_side: usize,
    dst_dir: String,
}

pub enum SftpInput {
    Mkdir(LineInput),
    Rename {
        from: String,
        input: LineInput,
    },
    Filter(LineInput),
    ConfirmDelete(Vec<Item>),
    ConfirmOverwrite {
        items: Vec<Item>,
        clash: usize,
    },
    Chmod {
        items: Vec<Item>,
        input: LineInput,
    },
    /// File di server berubah sejak dibuka untuk diedit.
    EditConflict(Box<EditJob>),
}

pub struct SftpView {
    pub conn: Arc<Connection>,
    pub host_label: String,
    pub panels: [Panel; 2],
    pub active: usize,
    pub transfers: Vec<Transfer>,
    next_tid: u64,
    pub input: Option<SftpInput>,
    pub show_hidden: bool,
    remote_home: String,
}

pub struct SftpReady {
    pub conn: Arc<Connection>,
    pub sftp: Arc<files::SftpSession>,
    pub remote_home: String,
}

pub enum SftpEvent {
    Listed {
        side: usize,
        path: String,
        result: Result<Vec<FileEntry>, String>,
    },
    OpDone {
        side: usize,
        result: Result<String, String>,
        select: Option<String>,
    },
    TransferDone {
        id: u64,
        result: Result<(), String>,
    },
    EditReady(Result<Box<EditJob>, String>),
    EditPushed(PushOutcome),
}

impl SftpView {
    pub fn new(ready: SftpReady, host_label: String) -> Self {
        let local_home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        Self {
            conn: ready.conn,
            host_label,
            panels: [
                Panel::new(Fs::Local, local_home),
                Panel::new(Fs::Remote(ready.sftp), ready.remote_home.clone()),
            ],
            active: REMOTE,
            transfers: Vec::new(),
            next_tid: 1,
            input: None,
            show_hidden: false,
            remote_home: ready.remote_home,
        }
    }

    pub fn running(&self) -> bool {
        self.transfers
            .iter()
            .any(|t| t.state == TransferState::Running)
    }
}

/// Aksi async yang dijalankan setelah borrow ke view dilepas.
enum Job {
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
    PushEdit {
        job: Box<EditJob>,
        force: bool,
    },
}

enum Op {
    Mkdir(String),
    Rename(String, String),
    Delete(Vec<Item>),
    Chmod(Vec<Item>, u32),
}

/// Mode permission oktal 1–4 digit (`644`, `0755`, `4755`).
pub(crate) fn parse_mode(s: &str) -> Option<u32> {
    let s = s.trim();
    if s.is_empty() || s.len() > 4 || !s.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return None;
    }
    u32::from_str_radix(s, 8).ok()
}

impl App {
    fn sftp_view_mut(&mut self, id: PaneId) -> Option<&mut SftpView> {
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
            .filter(|p| !matches!(p.state, PaneState::Ended(_)))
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
        // Sambung ulang: kembali ke direktori sebelumnya.
        if let Some(Resume::Sftp(paths)) = p.state.lost().map(|l| &l.resume) {
            for (panel, path) in view.panels.iter_mut().zip(paths) {
                panel.cwd = path.clone();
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

    fn run_job(&self, pane: PaneId, job: Job) {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let ev = match job {
                Job::FetchEdit { side, fs, path } => {
                    SftpEvent::EditReady(edit::fetch(pane, side, fs, path).await)
                }
                Job::PushEdit { job, force } => SftpEvent::EditPushed(edit::push(job, force).await),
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
                    let result = match op {
                        Op::Mkdir(p) => fs.mkdir(&p).await.map(|_| "Direktori dibuat".to_string()),
                        Op::Rename(a, b) => {
                            fs.rename(&a, &b).await.map(|_| "Nama diganti".to_string())
                        }
                        Op::Chmod(items, mode) => {
                            let mut r = Ok(());
                            for it in &items {
                                r = fs.chmod(&it.path, mode).await;
                                if r.is_err() {
                                    break;
                                }
                            }
                            r.map(|_| format!("Permission diubah ({} item)", items.len()))
                        }
                        Op::Delete(items) => {
                            let mut r = Ok(());
                            for it in &items {
                                r = fs.remove(&it.path, it.is_dir).await;
                                if r.is_err() {
                                    break;
                                }
                            }
                            r.map(|_| format!("{} item dihapus", items.len()))
                        }
                    }
                    .map_err(|e| format!("{e:#}"));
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
                                flash = Some((format!("Transfer selesai: {files} file"), false));
                            }
                            Err(e) => {
                                flash = Some((format!("Transfer gagal: {e}"), true));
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
                SftpEvent::EditReady(_) | SftpEvent::EditPushed(_) => {}
            }
        }
        if let Some((m, e)) = flash {
            self.flash(m, e);
        }
        for j in jobs {
            self.run_job(id, j);
        }
    }

    fn on_edit_ready(&mut self, r: Result<Box<EditJob>, String>) {
        match r {
            Ok(job) if self.pending_editor.is_none() && !self.editing => {
                self.pending_editor = Some(job)
            }
            Ok(_) => self.flash("Editor lain masih terbuka", true),
            Err(e) => self.flash(e, true),
        }
    }

    /// Dipanggil setelah editor ditutup.
    pub(crate) fn finish_edit(
        &mut self,
        job: Box<EditJob>,
        status: std::io::Result<std::process::ExitStatus>,
    ) {
        let status = match status {
            Ok(s) => s,
            Err(e) => {
                return self.flash(format!("Gagal menjalankan editor: {e}"), true);
            }
        };
        let now = std::fs::read(&job.local).ok();
        let changed = now.as_deref() != Some(job.original.as_slice());
        if !status.success() {
            let code = status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "?".into());
            let msg = if changed && job.remote.is_some() {
                format!(
                    "Editor keluar dengan kode {code}; tidak disimpan · salinan di {}",
                    job.keep_copy()
                )
            } else {
                format!("Editor keluar dengan kode {code}")
            };
            return self.flash(msg, true);
        }
        if !changed {
            return self.flash("Tidak ada perubahan", false);
        }
        let pane = job.pane;
        if job.remote.is_none() {
            let (side, name) = (job.side, job.name());
            self.on_edit_pushed(pane, PushOutcome::Saved { side, name });
            return;
        }
        self.flash(format!("Menyimpan {} ke server…", job.name()), false);
        self.run_job(pane, Job::PushEdit { job, force: false });
    }

    fn on_edit_pushed(&mut self, id: PaneId, outcome: PushOutcome) {
        match outcome {
            PushOutcome::Saved { side, name } => {
                let remote = side == REMOTE;
                if let Some(v) = self.sftp_view_mut(id) {
                    let p = &mut v.panels[side];
                    p.select_after = Some(name);
                    let job = Job::List {
                        side,
                        fs: p.fs.clone(),
                        path: p.cwd.clone(),
                    };
                    self.run_job(id, job);
                }
                self.flash(
                    if remote {
                        "Disimpan ke server"
                    } else {
                        "Disimpan"
                    },
                    false,
                );
            }
            PushOutcome::Conflict(job) => match self.sftp_view_mut(id) {
                Some(v) if v.input.is_none() => v.input = Some(SftpInput::EditConflict(job)),
                _ => {
                    let path = job.keep_copy();
                    self.flash(
                        format!("File di server berubah; tidak disimpan · salinan di {path}"),
                        true,
                    );
                }
            },
            PushOutcome::Failed(e, job) => {
                let path = job.keep_copy();
                self.flash(format!("Gagal menyimpan: {e} · salinan di {path}"), true);
            }
        }
        self.schedule();
    }

    pub(crate) fn sftp_key(&mut self, id: PaneId, k: KeyEvent) {
        let mut jobs = Vec::new();
        let mut flash: Option<(String, bool)> = None;
        {
            let Some(v) = self.sftp_view_mut(id) else {
                return;
            };
            if v.input.is_some() {
                sftp_input_key(v, k, &mut jobs, &mut flash);
            } else {
                sftp_browse_key(v, k, &mut jobs, &mut flash);
            }
        }
        if let Some((m, e)) = flash {
            self.flash(m, e);
        }
        for j in jobs {
            self.run_job(id, j);
        }
    }

    pub(crate) fn sftp_paste(&mut self, id: PaneId, text: &str) {
        let Some(v) = self.sftp_view_mut(id) else {
            return;
        };
        let input = match &mut v.input {
            Some(SftpInput::Mkdir(i))
            | Some(SftpInput::Filter(i))
            | Some(SftpInput::Rename { input: i, .. }) => i,
            _ => return,
        };
        for c in text.lines().next().unwrap_or("").chars() {
            input.handle_key(&KeyEvent::from(KeyCode::Char(c)));
        }
    }

    pub(crate) fn sftp_scroll(&mut self, id: PaneId, delta: i32) {
        if let Some(v) = self.sftp_view_mut(id) {
            let show = v.show_hidden;
            let p = &mut v.panels[v.active];
            let n = p.rows(show).len() as i32;
            p.selected = (p.selected as i32 + delta).clamp(0, (n - 1).max(0)) as usize;
        }
    }
}

fn open_dir(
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

fn start_copy(v: &mut SftpView, items: Vec<Item>, mode: CopyMode, jobs: &mut Vec<Job>) {
    let (a, b) = (v.active, 1 - v.active);
    let dst_dir = v.panels[b].cwd.clone();
    let progress = Arc::new(Progress::default());
    let id = v.next_tid;
    v.next_tid += 1;
    let upload = a == LOCAL;
    let what = if items.len() == 1 {
        items[0].path.rsplit('/').next().unwrap_or("").to_string()
    } else {
        format!("{} item", items.len())
    };
    v.transfers.push(Transfer {
        id,
        upload,
        label: if mode == CopyMode::Resume {
            format!("{what} → {dst_dir} (lanjutan)")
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

fn sftp_browse_key(
    v: &mut SftpView,
    k: KeyEvent,
    jobs: &mut Vec<Job>,
    flash: &mut Option<(String, bool)>,
) {
    let show = v.show_hidden;
    let side = v.active;
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let rows = v.panels[side].rows(show);
    let n = rows.len();
    let p = &mut v.panels[side];
    match k.code {
        KeyCode::Tab | KeyCode::BackTab => v.active = 1 - side,
        KeyCode::Char('j') | KeyCode::Down => {
            p.selected = (p.selected + 1).min(n.saturating_sub(1))
        }
        KeyCode::Char('k') | KeyCode::Up => p.selected = p.selected.saturating_sub(1),
        KeyCode::PageDown => p.selected = (p.selected + 10).min(n.saturating_sub(1)),
        KeyCode::PageUp => p.selected = p.selected.saturating_sub(10),
        KeyCode::Char('g') | KeyCode::Home => p.selected = 0,
        KeyCode::Char('G') | KeyCode::End => p.selected = n.saturating_sub(1),
        KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => match rows.get(p.selected) {
            Some(Row::Up) => {
                let from = p.cwd.rsplit('/').next().map(str::to_string);
                let up = files::parent(&p.cwd);
                open_dir(v, side, up, from, jobs);
            }
            Some(Row::Entry(i)) if p.entries[*i].is_dir => {
                let path = files::join(&p.cwd, &p.entries[*i].name);
                open_dir(v, side, path, None, jobs);
            }
            _ => {}
        },
        KeyCode::Backspace | KeyCode::Char('h') | KeyCode::Left => {
            if p.cwd != "/" {
                let from = p
                    .cwd
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .map(str::to_string);
                let up = files::parent(&p.cwd);
                open_dir(v, side, up, from, jobs);
            }
        }
        KeyCode::Char('~') => {
            let home = match side {
                LOCAL => std::env::var("HOME").unwrap_or_else(|_| "/".into()),
                _ => v.remote_home.clone(),
            };
            open_dir(v, side, home, None, jobs);
        }
        KeyCode::Char(' ') | KeyCode::Insert => {
            if let Some(Row::Entry(i)) = rows.get(p.selected) {
                let name = p.entries[*i].name.clone();
                if !p.marked.remove(&name) {
                    p.marked.insert(name);
                }
            }
            p.selected = (p.selected + 1).min(n.saturating_sub(1));
        }
        KeyCode::Char('a') => {
            if p.marked.is_empty() {
                p.marked = rows
                    .iter()
                    .filter_map(|r| match r {
                        Row::Entry(i) => Some(p.entries[*i].name.clone()),
                        _ => None,
                    })
                    .collect();
            } else {
                p.marked.clear();
            }
        }
        KeyCode::Char('.') => v.show_hidden = !v.show_hidden,
        KeyCode::Char('r') if ctrl => open_dir(v, side, v.panels[side].cwd.clone(), None, jobs),
        KeyCode::Char('R') => open_dir(v, side, v.panels[side].cwd.clone(), None, jobs),
        KeyCode::Char('/') => v.input = Some(SftpInput::Filter(LineInput::new(p.filter.clone()))),
        KeyCode::Esc if !p.filter.is_empty() => {
            p.filter.clear();
            p.selected = 0;
        }
        KeyCode::Char('m') | KeyCode::F(7) => {
            v.input = Some(SftpInput::Mkdir(LineInput::default()))
        }
        KeyCode::Char('r') | KeyCode::F(2) => {
            if let Some(Row::Entry(i)) = rows.get(p.selected) {
                let name = p.entries[*i].name.clone();
                v.input = Some(SftpInput::Rename {
                    from: name.clone(),
                    input: LineInput::new(name),
                });
            }
        }
        KeyCode::Char('e') | KeyCode::F(4) => {
            if let Some(Row::Entry(i)) = rows.get(p.selected) {
                let e = &p.entries[*i];
                if e.is_dir {
                    return;
                }
                if e.size > EDIT_LIMIT {
                    *flash = Some(("File terlalu besar untuk diedit (maks 10 MB)".into(), true));
                    return;
                }
                jobs.push(Job::FetchEdit {
                    side,
                    fs: p.fs.clone(),
                    path: files::join(&p.cwd, &e.name),
                });
            }
        }
        KeyCode::Char('p') => {
            let items = p.targets(show);
            if items.is_empty() {
                return;
            }
            let init = match (p.marked.is_empty(), rows.get(p.selected)) {
                (true, Some(Row::Entry(i))) => p.entries[*i]
                    .perms
                    .map(|m| format!("{:o}", m & 0o7777))
                    .unwrap_or_default(),
                _ => String::new(),
            };
            v.input = Some(SftpInput::Chmod {
                items,
                input: LineInput::new(init),
            });
        }
        KeyCode::Char('D') | KeyCode::Delete | KeyCode::F(8) => {
            let items = p.targets(show);
            if !items.is_empty() {
                v.input = Some(SftpInput::ConfirmDelete(items));
            }
        }
        KeyCode::Char('c') | KeyCode::F(5) => {
            let items = p.targets(show);
            if items.is_empty() {
                return;
            }
            let other = &v.panels[1 - side];
            if other.loading || other.error.is_some() {
                *flash = Some(("Panel tujuan belum siap".into(), true));
                return;
            }
            let clash = items
                .iter()
                .filter(|it| {
                    let name = it.path.rsplit('/').next().unwrap_or("");
                    other.entries.iter().any(|e| e.name == name)
                })
                .count();
            if clash > 0 {
                v.input = Some(SftpInput::ConfirmOverwrite { items, clash });
            } else {
                start_copy(v, items, CopyMode::Overwrite, jobs);
            }
        }
        KeyCode::Char('C') => {
            let mut n = 0;
            for t in v
                .transfers
                .iter()
                .filter(|t| t.state == TransferState::Running)
            {
                t.progress.cancel();
                n += 1;
            }
            if n > 0 {
                *flash = Some((format!("Membatalkan {n} transfer…"), false));
            }
        }
        _ => {}
    }
}

fn sftp_input_key(
    v: &mut SftpView,
    k: KeyEvent,
    jobs: &mut Vec<Job>,
    flash: &mut Option<(String, bool)>,
) {
    let side = v.active;
    let Some(input) = v.input.as_mut() else {
        return;
    };
    let field = match input {
        SftpInput::Mkdir(i)
        | SftpInput::Filter(i)
        | SftpInput::Rename { input: i, .. }
        | SftpInput::Chmod { input: i, .. } => Some(i),
        _ => None,
    };
    if let Some(field) = field {
        match k.code {
            KeyCode::Esc => {
                if matches!(input, SftpInput::Filter(_)) {
                    v.panels[side].filter.clear();
                }
                v.input = None;
            }
            KeyCode::Enter => {
                let p = &v.panels[side];
                match v.input.take() {
                    Some(SftpInput::Mkdir(i)) => {
                        let name = i.text().trim().to_string();
                        if !name.is_empty() && !name.contains('/') {
                            jobs.push(Job::Op {
                                side,
                                fs: p.fs.clone(),
                                op: Op::Mkdir(files::join(&p.cwd, &name)),
                                select: Some(name),
                            });
                        }
                    }
                    Some(SftpInput::Chmod { items, input }) => match parse_mode(input.text()) {
                        Some(mode) => {
                            let fs = p.fs.clone();
                            v.panels[side].marked.clear();
                            jobs.push(Job::Op {
                                side,
                                fs,
                                op: Op::Chmod(items, mode),
                                select: None,
                            });
                        }
                        None => {
                            *flash = Some((
                                "Mode tidak valid: pakai 3–4 digit oktal, mis. 644 atau 0755"
                                    .into(),
                                true,
                            ));
                            v.input = Some(SftpInput::Chmod { items, input });
                        }
                    },
                    Some(SftpInput::Rename { from, input }) => {
                        let to = input.text().trim().to_string();
                        if !to.is_empty() && to != from && !to.contains('/') {
                            let op =
                                Op::Rename(files::join(&p.cwd, &from), files::join(&p.cwd, &to));
                            jobs.push(Job::Op {
                                side,
                                fs: p.fs.clone(),
                                op,
                                select: Some(to),
                            });
                        }
                    }
                    _ => {}
                }
            }
            _ => {
                field.handle_key(&k);
                if let SftpInput::Filter(i) = input {
                    let f = i.text().to_string();
                    let p = &mut v.panels[side];
                    p.filter = f;
                    p.selected = 0;
                }
            }
        }
        return;
    }
    // Konfirmasi y/n (timpa: t/y/Enter, l = lanjutkan).
    let yes = matches!(k.code, KeyCode::Char('y') | KeyCode::Enter);
    let overwrite = yes || matches!(k.code, KeyCode::Char('t'));
    let resume = matches!(k.code, KeyCode::Char('l'));
    match v.input.take() {
        Some(SftpInput::EditConflict(job)) if matches!(k.code, KeyCode::Char('t')) => {
            jobs.push(Job::PushEdit { job, force: true });
        }
        Some(SftpInput::EditConflict(job)) => {
            let path = job.keep_copy();
            *flash = Some((
                format!("Tidak disimpan ke server · salinan di {path}"),
                false,
            ));
        }
        Some(SftpInput::ConfirmDelete(items)) if yes => {
            let p = &v.panels[side];
            jobs.push(Job::Op {
                side,
                fs: p.fs.clone(),
                op: Op::Delete(items),
                select: None,
            });
        }
        Some(SftpInput::ConfirmOverwrite { items, .. }) if resume => {
            start_copy(v, items, CopyMode::Resume, jobs)
        }
        Some(SftpInput::ConfirmOverwrite { items, .. }) if overwrite => {
            start_copy(v, items, CopyMode::Overwrite, jobs)
        }
        _ => {}
    }
}

/// "1.5 MB" dsb.
pub fn human_size(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

/// "YYYY-MM-DD HH:MM" (UTC) dari detik epoch.
pub fn format_time(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Algoritma civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1536), "1.5 KB");
        assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_time(0), "1970-01-01 00:00");
        assert_eq!(format_time(1_766_000_000), "2025-12-17 19:33");
        assert_eq!(format_time(951_782_400), "2000-02-29 00:00");
    }

    #[test]
    fn panel_rows_filter_and_targets() {
        let mut p = Panel::new(Fs::Local, "/home/x".into());
        let e = |name: &str, is_dir| FileEntry {
            name: name.into(),
            is_dir,
            is_link: false,
            size: 1,
            mtime: None,
            perms: None,
        };
        p.entries = vec![e("docs", true), e(".hidden", false), e("a.txt", false)];
        assert_eq!(p.rows(false), [Row::Up, Row::Entry(0), Row::Entry(2)]);
        assert_eq!(p.rows(true).len(), 4);
        p.filter = "TXT".into();
        assert_eq!(p.rows(false), [Row::Up, Row::Entry(2)]);
        p.filter.clear();
        p.selected = 1;
        assert_eq!(p.targets(false)[0].path, "/home/x/docs");
        p.marked.insert("a.txt".into());
        let t = p.targets(false);
        assert_eq!(
            (t.len(), t[0].path.as_str(), t[0].is_dir),
            (1, "/home/x/a.txt", false)
        );
        let root = Panel::new(Fs::Local, "/".into());
        assert!(!root.rows(true).contains(&Row::Up));
    }

    #[test]
    fn chmod_mode_parsing() {
        assert_eq!(parse_mode("644"), Some(0o644));
        assert_eq!(parse_mode(" 0755 "), Some(0o755));
        assert_eq!(parse_mode("4755"), Some(0o4755));
        for bad in ["8", "abc", "", "77777", "-1", "6 4"] {
            assert_eq!(parse_mode(bad), None, "{bad:?}");
        }
    }
}
