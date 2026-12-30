//! Tab dan pane: tiap tab berisi satu atau lebih pane (split), tiap pane satu
//! sesi terminal. Pane ke host yang sama memakai koneksi SSH bersama.

use crate::session_log::LogSlot;
use std::sync::Arc;

use tokio::time::Instant;

use ratatui::layout::Rect;
use shelm_core::HostTarget;
use shelm_ssh::{Connection, ShellChannel, ShellOpts};
use shelm_term::AlacrittyBackend;

use crate::app::{App, View};
use crate::hostlist::{Entry, Source};
use crate::layout::{Dir, Node, PaneId, RATIO_STEP, SepHit, SplitDir, neighbor};
use crate::reconnect::{Lost, Resume};
use crate::session::{AppEvent, Connected, Leftover, SessionHandle, spawn_session};
use crate::sftp_ui::{SftpReady, SftpView};
use crate::snip_ui::SnippetRun;

pub enum PaneState {
    Connecting,
    Live {
        session: SessionHandle,
        conn: Arc<Connection>,
    },
    /// Browser SFTP dua panel.
    Sftp(Box<SftpView>),
    /// Hasil snippet di banyak host.
    Snippet(Box<SnippetRun>),
    /// Koneksi putus; menunggu atau sedang menyambung ulang.
    Lost(Box<Lost>),
    /// Sesi berakhir. `restorable` = berakhir bukan karena `exit` (mis. gagal
    /// connect / sambung ulang menyerah), jadi tetap masuk snapshot sesi.
    Ended {
        msg: String,
        restorable: bool,
    },
}

impl PaneState {
    /// Koneksi SSH yang dipakai pane ini, bila hidup.
    pub fn conn(&self) -> Option<&Arc<Connection>> {
        match self {
            PaneState::Live { conn, .. } => Some(conn),
            PaneState::Sftp(v) => Some(&v.conn),
            _ => None,
        }
    }

    pub fn lost(&self) -> Option<&Lost> {
        match self {
            PaneState::Lost(l) => Some(l),
            _ => None,
        }
    }

    fn lost_mut(&mut self) -> Option<&mut Lost> {
        match self {
            PaneState::Lost(l) => Some(l),
            _ => None,
        }
    }

    pub fn is_live(&self) -> bool {
        matches!(
            self,
            PaneState::Live { .. } | PaneState::Sftp(_) | PaneState::Snippet(_)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneKind {
    Terminal,
    Sftp,
    Snippet,
}

/// Asal informasi direktori kerja pane, dari yang paling lemah.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum CwdSource {
    #[default]
    None,
    /// Dari snapshot sesi sebelumnya.
    Restored,
    /// Judul jendela `user@host: path`.
    Title,
    /// Dibaca dari `/proc/<pid>/cwd` shell (penanda `LC_SHELM_PANE`).
    Probe,
    /// Dilaporkan shell lewat OSC 7.
    Osc7,
}

pub struct Pane {
    pub id: PaneId,
    pub name: String,
    pub source: Source,
    pub target: HostTarget,
    pub state: PaneState,
    pub title: Option<String>,
    pub kind: PaneKind,
    /// Penanda unik pane di server (`LC_SHELM_PANE`), tetap saat sambung ulang.
    pub token: String,
    /// Direktori kerja terakhir yang diketahui.
    pub cwd: Option<String>,
    pub cwd_src: CwdSource,
    /// Session log; tetap hidup saat sambung ulang.
    pub log: LogSlot,
    /// User mematikan log di pane ini (`^a g`): jangan nyalakan otomatis lagi.
    pub log_off: bool,
    /// Pane dipulihkan dari sesi lama yang sedang merekam (M45): mulai log
    /// baru saat tersambung. Isinya path log lama (boleh kosong).
    pub log_resume: Option<String>,
    /// Folder awal panel SFTP [lokal, remote] dari workspace (M23).
    pub sftp_start: Option<[String; 2]>,
}

/// Token acak 16 hex untuk `LC_SHELM_PANE`.
pub fn new_token(id: PaneId) -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::hash::RandomState::new().build_hasher();
    h.write_u64(id);
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    h.write_u32(std::process::id());
    format!("{:016x}", h.finish())
}

impl Pane {
    pub(crate) fn new(id: PaneId, entry: &Entry, kind: PaneKind) -> Self {
        Self {
            kind,
            id,
            name: entry.host.name.clone(),
            source: entry.source.clone(),
            target: entry.target.clone(),
            state: PaneState::Connecting,
            title: None,
            token: new_token(id),
            cwd: None,
            cwd_src: CwdSource::None,
            log: LogSlot::default(),
            log_off: false,
            log_resume: None,
            sftp_start: None,
        }
    }

    /// Catat direktori kerja bila sumbernya tidak lebih lemah dari yang ada.
    pub fn set_cwd(&mut self, cwd: String, src: CwdSource) {
        if src >= self.cwd_src {
            self.cwd = Some(cwd);
            self.cwd_src = src;
        }
    }

    /// Nama untuk tab bar.
    pub fn display_name(&self) -> String {
        match self.kind {
            PaneKind::Terminal => self.name.clone(),
            PaneKind::Sftp => format!("SFTP {}", self.name),
            PaneKind::Snippet => self.name.clone(),
        }
    }

    pub fn session(&self) -> Option<&SessionHandle> {
        match &self.state {
            PaneState::Live { session, .. } => Some(session),
            _ => None,
        }
    }
}

pub struct Tab {
    pub panes: Vec<Pane>,
    pub layout: Node,
    pub focus: PaneId,
    /// Hanya pane aktif yang ditampilkan, memenuhi tab.
    pub zoom: bool,
    /// Ketikan dikirim ke semua pane di tab.
    pub broadcast: bool,
    /// Ada output baru saat tab tidak aktif.
    pub activity: bool,
}

impl Tab {
    pub(crate) fn new(pane: Pane) -> Self {
        let id = pane.id;
        Self {
            panes: vec![pane],
            layout: Node::Leaf(id),
            focus: id,
            zoom: false,
            broadcast: false,
            activity: false,
        }
    }

    pub fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.panes.iter().find(|p| p.id == id)
    }

    pub fn focused(&self) -> Option<&Pane> {
        self.pane(self.focus)
    }

    /// Nama tab: pane aktif, plus jumlah pane lain.
    pub fn name(&self) -> String {
        let base = self.focused().map(Pane::display_name).unwrap_or_default();
        match self.panes.len() {
            0 | 1 => base,
            n => format!("{base} +{}", n - 1),
        }
    }

    /// Area tiap pane yang terlihat.
    pub fn rects(&self, area: Rect) -> Vec<(PaneId, Rect)> {
        if self.zoom || self.panes.len() == 1 {
            vec![(self.focus, area)]
        } else {
            self.layout.rects(area)
        }
    }

    /// Ringkasan status untuk tab bar.
    pub fn status(&self) -> TabStatus {
        if self.panes.iter().any(|p| p.state.is_live()) {
            TabStatus::Live
        } else if self
            .panes
            .iter()
            .any(|p| matches!(p.state, PaneState::Connecting | PaneState::Lost(_)))
        {
            TabStatus::Connecting
        } else {
            TabStatus::Ended
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabStatus {
    Connecting,
    Live,
    Ended,
}

/// Lepas satu referensi koneksi; putuskan bila tidak ada pane lain yang memakainya.
fn release(state: PaneState) {
    let conn = match state {
        PaneState::Live { conn, .. } => conn,
        PaneState::Sftp(v) => {
            // Batalkan transfer yang masih berjalan di pane ini.
            for t in &v.transfers {
                t.progress.cancel();
            }
            v.conn
        }
        _ => return,
    };
    if Arc::strong_count(&conn) == 1 {
        tokio::spawn(async move { shelm_ssh::disconnect(&conn).await });
    }
}

impl App {
    pub(crate) fn new_pane_id(&mut self) -> PaneId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// (indeks tab, indeks pane) untuk sebuah pane id.
    pub(crate) fn locate(&self, id: PaneId) -> Option<(usize, usize)> {
        self.tabs
            .iter()
            .enumerate()
            .find_map(|(ti, t)| t.panes.iter().position(|p| p.id == id).map(|pi| (ti, pi)))
    }

    pub(crate) fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        let (ti, pi) = self.locate(id)?;
        Some(&mut self.tabs[ti].panes[pi])
    }

    pub(crate) fn active_tab(&self) -> Option<&Tab> {
        match self.view {
            View::Tab(i) => self.tabs.get(i),
            View::Hosts => None,
        }
    }

    pub(crate) fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        match self.view {
            View::Tab(i) => self.tabs.get_mut(i),
            View::Hosts => None,
        }
    }

    /// Sesi pane aktif di tab aktif.
    pub(crate) fn live_session(&self) -> Option<&SessionHandle> {
        self.active_tab()?.focused()?.session()
    }

    /// Area pane yang terlihat di tab aktif.
    pub(crate) fn visible_rects(&self) -> Vec<(PaneId, Rect)> {
        self.active_tab()
            .map(|t| t.rects(self.pane()))
            .unwrap_or_default()
    }

    /// Sesuaikan ukuran terminal semua sesi dengan tata letak saat ini.
    pub(crate) fn relayout(&mut self) {
        let area = self.pane();
        for t in &self.tabs {
            for (id, r) in t.rects(area) {
                if let Some(s) = t.pane(id).and_then(Pane::session) {
                    s.resize(r.width.max(2), r.height.max(1));
                }
            }
        }
    }

    pub(crate) fn connect_in_new_tab(&mut self, entry: &Entry) {
        self.open_in_new_tab(entry, PaneKind::Terminal);
    }

    /// Buka SFTP ke host `entry` di tab baru.
    pub(crate) fn sftp_in_new_tab(&mut self, entry: &Entry) {
        self.open_in_new_tab(entry, PaneKind::Sftp);
    }

    /// Tab baru berisi pane hasil snippet.
    pub(crate) fn open_result_pane(&mut self, run: SnippetRun) -> PaneId {
        let id = self.new_pane_id();
        let pane = Pane {
            id,
            name: format!("▶ {}", run.name),
            source: Source::Shelm(String::new()),
            target: HostTarget::default(),
            state: PaneState::Snippet(Box::new(run)),
            title: None,
            kind: PaneKind::Snippet,
            token: new_token(id),
            cwd: None,
            cwd_src: CwdSource::None,
            log: LogSlot::default(),
            log_off: false,
            log_resume: None,
            sftp_start: None,
        };
        self.tabs.push(Tab::new(pane));
        self.view = View::Tab(self.tabs.len() - 1);
        self.last_tab = self.tabs.len() - 1;
        id
    }

    fn open_in_new_tab(&mut self, entry: &Entry, kind: PaneKind) {
        let id = self.new_pane_id();
        self.tabs.push(Tab::new(Pane::new(id, entry, kind)));
        self.view = View::Tab(self.tabs.len() - 1);
        self.last_tab = self.tabs.len() - 1;
        self.start_connect(id, entry.target.clone());
    }

    /// Buka host `entry` sebagai split di tab terakhir yang dipakai.
    pub(crate) fn connect_in_split(&mut self, entry: &Entry) {
        let ti = self.last_tab;
        if ti >= self.tabs.len() {
            self.connect_in_new_tab(entry);
            return;
        }
        let id = self.new_pane_id();
        let tab = &mut self.tabs[ti];
        tab.layout.split(tab.focus, SplitDir::Vertical, id);
        tab.panes.push(Pane::new(id, entry, PaneKind::Terminal));
        tab.focus = id;
        tab.zoom = false;
        self.view = View::Tab(ti);
        self.relayout();
        self.start_connect(id, entry.target.clone());
    }

    /// Split pane aktif: host yang sama, memakai koneksi yang sudah ada bila hidup.
    pub(crate) fn split_focused(&mut self, dir: SplitDir) {
        self.split_with(dir, PaneKind::Terminal);
    }

    /// `^a s`: buka SFTP di samping pane aktif (koneksi bersama).
    pub(crate) fn sftp_beside(&mut self) {
        self.split_with(SplitDir::Vertical, PaneKind::Sftp);
    }

    fn split_with(&mut self, dir: SplitDir, kind: PaneKind) {
        let View::Tab(ti) = self.view else { return };
        let id = self.new_pane_id();
        let tab = &mut self.tabs[ti];
        let Some(src) = tab.focused() else { return };
        let mut pane = Pane {
            id,
            name: src.name.clone(),
            source: src.source.clone(),
            target: src.target.clone(),
            state: PaneState::Connecting,
            title: None,
            kind,
            token: new_token(id),
            // Split baru mulai di folder pane asalnya.
            cwd: src.cwd.clone(),
            cwd_src: src.cwd_src.min(CwdSource::Restored),
            // Split punya log sendiri; menyala otomatis bila host `log = true`.
            log: LogSlot::default(),
            log_off: false,
            log_resume: None,
            sftp_start: None,
        };
        let conn = src.state.conn().cloned();
        tab.layout.split(tab.focus, dir, id);
        tab.focus = id;
        tab.zoom = false;
        let target = pane.target.clone();
        pane.state = PaneState::Connecting;
        tab.panes.push(pane);
        self.relayout();
        match conn {
            Some(conn) => self.start_on(id, conn, target),
            None => self.start_connect(id, target),
        }
    }

    pub(crate) fn focus_dir(&mut self, dir: Dir) {
        let area = self.pane();
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        if tab.zoom {
            return;
        }
        if let Some(next) = neighbor(&tab.layout.rects(area), tab.focus, dir) {
            tab.focus = next;
        }
    }

    pub(crate) fn focus_pane(&mut self, id: PaneId) {
        if let Some(tab) = self.active_tab_mut()
            && tab.pane(id).is_some()
        {
            tab.focus = id;
        }
    }

    /// Geser pemisah pane aktif ke arah `dir`.
    pub(crate) fn resize_focused(&mut self, dir: Dir) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        if tab.zoom || tab.panes.len() < 2 {
            return;
        }
        if tab.layout.resize(tab.focus, dir, RATIO_STEP) {
            self.relayout();
        }
    }

    /// Samakan ukuran semua pane di tab aktif.
    pub(crate) fn equalize_panes(&mut self) {
        if let Some(tab) = self.active_tab_mut() {
            tab.layout.equalize();
            self.relayout();
        }
    }

    /// Garis pemisah pane di bawah kursor mouse (tab aktif, tanpa zoom).
    pub(crate) fn separator_at(&self, x: u16, y: u16) -> Option<SepHit> {
        let tab = self.active_tab()?;
        if tab.zoom || tab.panes.len() < 2 {
            return None;
        }
        tab.layout.separator_at(self.pane(), x, y)
    }

    /// Geser pemisah yang sedang di-drag ke posisi mouse.
    pub(crate) fn drag_separator(&mut self, hit: &SepHit, x: u16, y: u16) -> bool {
        let Some(tab) = self.active_tab_mut() else {
            return false;
        };
        let changed = tab.layout.drag_separator(hit, x, y);
        if changed {
            self.relayout();
        }
        changed
    }

    pub(crate) fn toggle_zoom(&mut self) {
        if let Some(tab) = self.active_tab_mut()
            && tab.panes.len() > 1
        {
            tab.zoom = !tab.zoom;
        }
        self.relayout();
    }

    pub(crate) fn toggle_broadcast(&mut self) {
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        tab.broadcast = !tab.broadcast;
        let msg = if tab.broadcast {
            "Broadcast on: typing goes to all panes"
        } else {
            "Broadcast off"
        };
        let on = tab.broadcast;
        self.flash(msg, on);
    }

    /// Kirim input ke pane aktif, atau ke semua pane hidup bila broadcast.
    pub(crate) fn send_to_active(&self, make: impl Fn(&SessionHandle) -> Option<Vec<u8>>) {
        let Some(tab) = self.active_tab() else { return };
        let targets: Vec<&SessionHandle> = if tab.broadcast {
            tab.panes.iter().filter_map(Pane::session).collect()
        } else {
            tab.focused().and_then(Pane::session).into_iter().collect()
        };
        for s in targets {
            if let Some(bytes) = make(s) {
                s.backend.scroll(0);
                s.send_input(bytes);
            }
        }
    }

    pub(crate) fn close_focused_pane(&mut self) {
        if let View::Tab(ti) = self.view
            && let Some(id) = self.tabs.get(ti).map(|t| t.focus)
        {
            self.close_pane(ti, id);
        }
    }

    pub(crate) fn close_pane(&mut self, ti: usize, id: PaneId) {
        let Some(tab) = self.tabs.get_mut(ti) else {
            return;
        };
        let Some(pi) = tab.panes.iter().position(|p| p.id == id) else {
            return;
        };
        let pane = tab.panes.remove(pi);
        release(pane.state);
        self.history_end(id, shelm_core::history::EndStatus::Closed);
        let Some(tab) = self.tabs.get_mut(ti) else {
            return;
        };
        match std::mem::replace(&mut tab.layout, Node::Leaf(0)).remove(id) {
            Some(layout) => {
                tab.layout = layout;
                if tab.focus == id {
                    tab.focus = tab.layout.panes()[0];
                }
                if tab.panes.len() == 1 {
                    tab.zoom = false;
                    tab.broadcast = false;
                }
                self.relayout();
            }
            None => self.close_tab(ti),
        }
    }

    pub(crate) fn close_tab(&mut self, ti: usize) {
        if ti >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(ti);
        for p in tab.panes {
            release(p.state);
            self.history_end(p.id, shelm_core::history::EndStatus::Closed);
        }
        self.view = if self.tabs.is_empty() {
            View::Hosts
        } else {
            View::Tab(ti.min(self.tabs.len() - 1))
        };
        self.last_tab = match self.view {
            View::Tab(i) => i,
            View::Hosts => 0,
        };
    }

    pub(crate) fn reconnect(&mut self, id: PaneId) {
        let Some(p) = self.pane_mut(id) else { return };
        p.state = PaneState::Connecting;
        p.title = None;
        let target = p.target.clone();
        self.start_connect(id, target);
    }

    /// Jumlah pane yang belum berakhir (untuk konfirmasi keluar).
    pub(crate) fn open_pane_count(&self) -> usize {
        self.tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|p| {
                matches!(
                    p.state,
                    PaneState::Connecting
                        | PaneState::Live { .. }
                        | PaneState::Sftp(_)
                        | PaneState::Lost(_)
                )
            })
            .count()
    }

    fn pane_size(&self, id: PaneId) -> (u16, u16) {
        let area = self.pane();
        self.locate(id)
            .and_then(|(ti, _)| {
                self.tabs[ti]
                    .rects(area)
                    .into_iter()
                    .find(|(p, _)| *p == id)
            })
            .map(|(_, r)| (r.width.max(2), r.height.max(1)))
            .unwrap_or((area.width, area.height))
    }

    fn pane_kind(&self, id: PaneId) -> PaneKind {
        self.locate(id)
            .map(|(ti, pi)| self.tabs[ti].panes[pi].kind)
            .unwrap_or(PaneKind::Terminal)
    }

    /// Emulator lama pane yang sedang disambung ulang, bila ada.
    fn leftover(&self, id: PaneId) -> Option<Leftover> {
        let (ti, pi) = self.locate(id)?;
        match &self.tabs[ti].panes[pi].state.lost()?.resume {
            Resume::Terminal(l) => l.clone(),
            Resume::Sftp(_) => None,
        }
    }

    /// Slot session log pane (kosong bila pane tidak ditemukan).
    fn log_slot(&self, id: PaneId) -> LogSlot {
        self.locate(id)
            .map(|(ti, pi)| self.tabs[ti].panes[pi].log.clone())
            .unwrap_or_default()
    }

    /// Opsi shell untuk pane: penanda `LC_SHELM_PANE` dan folder terakhir.
    fn shell_opts(&self, id: PaneId) -> ShellOpts {
        let Some((ti, pi)) = self.locate(id) else {
            return ShellOpts::default();
        };
        let p = &self.tabs[ti].panes[pi];
        ShellOpts {
            env: vec![("LC_SHELM_PANE".into(), p.token.clone())],
            cwd: p.cwd.clone(),
        }
    }

    pub(crate) fn start_connect(&self, id: PaneId, target: HostTarget) {
        let tx = self.tx.clone();
        let prompter = self.prompter.with_context(id);
        let known_hosts = self.paths.known_hosts();
        let size = self.pane_size(id);
        let kind = self.pane_kind(id);
        let leftover = self.leftover(id);
        let opts = self.shell_opts(id);
        let log = self.log_slot(id);
        let host_id = self
            .locate(id)
            .map(|(ti, pi)| self.tabs[ti].panes[pi].source.id().to_string());
        tokio::spawn(async move {
            let ev = match shelm_ssh::connect(&target, known_hosts, prompter).await {
                Ok(conn) => {
                    let conn = Arc::new(conn);
                    if let Some(h) = host_id {
                        let _ = tx.send(AppEvent::ConnUp(h, Arc::downgrade(&conn))).await;
                    }
                    open_pane(
                        id,
                        kind,
                        conn,
                        &target,
                        size,
                        tx.clone(),
                        (leftover, opts, log),
                    )
                    .await
                }
                Err(e) => AppEvent::ConnectFailed(id, format!("{e:#}")),
            };
            let _ = tx.send(ev).await;
        });
    }

    /// Buka shell / SFTP baru di koneksi yang sudah ada (tanpa login ulang).
    pub(crate) fn start_on_conn(&self, id: PaneId, conn: Arc<Connection>, target: HostTarget) {
        self.start_on(id, conn, target);
    }

    fn start_on(&self, id: PaneId, conn: Arc<Connection>, target: HostTarget) {
        let tx = self.tx.clone();
        let size = self.pane_size(id);
        let kind = self.pane_kind(id);
        let leftover = self.leftover(id);
        let opts = self.shell_opts(id);
        let log = self.log_slot(id);
        tokio::spawn(async move {
            let ev = open_pane(
                id,
                kind,
                conn,
                &target,
                size,
                tx.clone(),
                (leftover, opts, log),
            )
            .await;
            let _ = tx.send(ev).await;
        });
    }

    pub(crate) async fn shutdown(&mut self) {
        self.close_logs();
        self.history_close_all();
        self.metrics_flush_all();
        let mut conns: Vec<Arc<Connection>> = Vec::new();
        for c in self.shutdown_forwards() {
            if !conns.iter().any(|x| Arc::ptr_eq(x, &c)) {
                conns.push(c);
            }
        }
        for p in self.tabs.drain(..).flat_map(|t| t.panes) {
            if let Some(conn) = p.state.conn()
                && !conns.iter().any(|c| Arc::ptr_eq(c, conn))
            {
                conns.push(conn.clone());
            }
        }
        for c in conns {
            let _ = tokio::time::timeout(
                std::time::Duration::from_millis(300),
                shelm_ssh::disconnect(&c),
            )
            .await;
        }
    }

    // --- Event sesi ---

    pub(crate) fn on_dirty(&mut self, id: PaneId) -> bool {
        let Some((ti, _)) = self.locate(id) else {
            return false;
        };
        if self.view == View::Tab(ti) {
            return true;
        }
        let t = &mut self.tabs[ti];
        !std::mem::replace(&mut t.activity, true)
    }

    pub(crate) fn on_closed(&mut self, id: PaneId, status: Option<u32>, lost: bool) {
        let now = Instant::now();
        let Some((ti, pi)) = self.locate(id) else {
            return;
        };
        let p = &mut self.tabs[ti].panes[pi];
        let dropped = status.is_none()
            && (lost || p.state.conn().is_some_and(|c| c.is_closed()))
            && matches!(p.state, PaneState::Live { .. });
        if !dropped {
            self.history_end(id, shelm_core::history::EndStatus::Closed);
            let Some((ti, pi)) = self.locate(id) else {
                return;
            };
            let p = &mut self.tabs[ti].panes[pi];
            let msg = match status {
                Some(code) => format!("Session ended (exit {code})"),
                None => "Server closed the connection".to_string(),
            };
            let old = std::mem::replace(
                &mut p.state,
                PaneState::Ended {
                    msg,
                    restorable: false,
                },
            );
            release(old);
            return;
        }
        let PaneState::Live { session, conn } =
            std::mem::replace(&mut p.state, PaneState::Connecting)
        else {
            unreachable!()
        };
        let resume = Resume::Terminal(Some(session.leftover()));
        self.mark_lost(ti, pi, conn, resume, now);
        self.history_end(id, shelm_core::history::EndStatus::Disconnected);
    }

    /// Pindahkan pane ke state `Lost`. Bila pane lain di grup yang sama
    /// sudah menunggu, ikuti jadwal grup itu.
    fn mark_lost(
        &mut self,
        ti: usize,
        pi: usize,
        conn: Arc<Connection>,
        resume: Resume,
        now: Instant,
    ) {
        let mut lost = Lost::new("SSH connection lost".into(), conn, resume, now);
        let group = lost.group();
        if let Some(peer) = self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .find_map(|p| p.state.lost().filter(|l| l.group() == group))
        {
            lost.attempt = peer.attempt;
            lost.retry_at = peer.retry_at;
        }
        self.tabs[ti].panes[pi].state = PaneState::Lost(Box::new(lost));
    }

    /// Tick 1 detik: tandai pane SFTP yang koneksinya putus, lalu mulai
    /// percobaan sambung ulang yang hitungan mundurnya habis. `true` bila
    /// layar perlu digambar ulang.
    pub(crate) fn reconnect_tick(&mut self) -> bool {
        let now = Instant::now();
        let mut changed = false;
        // Pane SFTP tidak menerima `Closed`; cek koneksinya langsung.
        let dead_sftp: Vec<(usize, usize)> = self
            .tabs
            .iter()
            .enumerate()
            .flat_map(|(ti, t)| t.panes.iter().enumerate().map(move |(pi, p)| (ti, pi, p)))
            .filter(|(_, _, p)| matches!(&p.state, PaneState::Sftp(v) if v.conn.is_closed()))
            .map(|(ti, pi, _)| (ti, pi))
            .collect();
        for (ti, pi) in dead_sftp {
            let PaneState::Sftp(v) =
                std::mem::replace(&mut self.tabs[ti].panes[pi].state, PaneState::Connecting)
            else {
                continue;
            };
            for t in &v.transfers {
                t.progress.cancel();
            }
            let paths = [v.panels[0].cwd.clone(), v.panels[1].cwd.clone()];
            let pid = self.tabs[ti].panes[pi].id;
            self.mark_lost(ti, pi, v.conn.clone(), Resume::Sftp(paths), now);
            self.history_end(pid, shelm_core::history::EndStatus::Disconnected);
            changed = true;
        }
        // Satu percobaan per grup.
        let due: Vec<PaneId> = self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|p| p.state.lost().is_some_and(|l| l.due(now)))
            .map(|p| p.id)
            .collect();
        for id in due {
            let Some(group) = self.lost_group(id) else {
                continue;
            };
            if self.reconnect_leaders.values().any(|g| *g == group) {
                continue;
            }
            self.for_group(group, |l| l.start_attempt());
            self.reconnect_leaders.insert(id, group);
            if let Some(p) = self.pane_mut(id) {
                p.title = None;
                let target = p.target.clone();
                self.start_connect(id, target);
            }
            changed = true;
        }
        // Hitungan mundur yang terlihat perlu digambar ulang tiap detik.
        changed
            || self
                .active_tab()
                .is_some_and(|t| t.panes.iter().any(|p| p.state.lost().is_some()))
    }

    fn lost_group(&self, id: PaneId) -> Option<usize> {
        let (ti, pi) = self.locate(id)?;
        self.tabs[ti].panes[pi].state.lost().map(Lost::group)
    }

    /// Jalankan `f` untuk setiap pane `Lost` di grup `group`.
    fn for_group(&mut self, group: usize, mut f: impl FnMut(&mut Lost)) {
        for p in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
            if let Some(l) = p.state.lost_mut().filter(|l| l.group() == group) {
                f(l);
            }
        }
    }

    /// Tombol di pane `Lost`: Enter = sambung sekarang, Esc = batal, x = tutup.
    pub(crate) fn lost_key(&mut self, ti: usize, id: PaneId, code: crossterm::event::KeyCode) {
        use crossterm::event::KeyCode;
        let Some(group) = self.lost_group(id) else {
            return;
        };
        match code {
            KeyCode::Enter => {
                let now = Instant::now();
                self.for_group(group, |l| {
                    if l.retry_at.is_some() {
                        l.retry_at = Some(now);
                    }
                });
                self.reconnect_tick();
            }
            KeyCode::Esc => self.end_group(group, "Reconnect canceled".into()),
            KeyCode::Char('x') => self.close_pane(ti, id),
            _ => {}
        }
    }

    /// Akhiri semua pane di grup: kembali ke `Ended` (sambung ulang manual `r`).
    fn end_group(&mut self, group: usize, msg: String) {
        self.reconnect_leaders.retain(|_, g| *g != group);
        for p in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
            if p.state.lost().is_some_and(|l| l.group() == group) {
                p.state = PaneState::Ended {
                    msg: msg.clone(),
                    restorable: true,
                };
            }
        }
    }

    /// Leader grup tersambung: pane lain di grup memakai koneksi barunya.
    pub(crate) fn resume_followers(&mut self, leader: PaneId, conn: &Arc<Connection>) {
        let Some(group) = self.reconnect_leaders.remove(&leader) else {
            return;
        };
        let followers: Vec<(PaneId, HostTarget)> = self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|p| p.id != leader && p.state.lost().is_some_and(|l| l.group() == group))
            .map(|p| (p.id, p.target.clone()))
            .collect();
        for (id, target) in followers {
            self.start_on(id, conn.clone(), target);
        }
    }

    pub(crate) fn on_connected(&mut self, id: PaneId, c: Connected) {
        self.resume_followers(id, &c.conn);
        let size = self.pane_size(id);
        let ended = self
            .pane_mut(id)
            .is_none_or(|p| matches!(p.state, PaneState::Ended { .. }));
        if ended {
            // Pane sudah ditutup atau sambung ulang dibatalkan selama proses koneksi.
            self.discard_pending_for(id);
            release(PaneState::Live {
                session: c.session,
                conn: c.conn,
            });
            return;
        }
        let Some(p) = self.pane_mut(id) else { return };
        c.session.resize(size.0, size.1);
        p.state = PaneState::Live {
            session: c.session,
            conn: c.conn,
        };
        self.save_pending_for(id);
        self.auto_log(id);
        self.history_start(id);
    }

    pub(crate) fn on_connect_failed(&mut self, id: PaneId, err: String) {
        self.discard_pending_for(id);
        // Leader grup gagal: jadwalkan ulang seluruh grup, atau menyerah.
        if let Some(group) = self.reconnect_leaders.remove(&id) {
            let now = Instant::now();
            let mut more = true;
            self.for_group(group, |l| {
                l.last_error = Some(err.clone());
                more = l.schedule_retry(now);
            });
            if !more {
                self.end_group(
                    group,
                    format!(
                        "Reconnect failed after {} attempts: {err}",
                        crate::reconnect::MAX_ATTEMPTS
                    ),
                );
            }
            return;
        }
        self.history_fail(id, &err);
        if let Some(p) = self.pane_mut(id) {
            p.state = PaneState::Ended {
                msg: format!("Failed to connect: {err}"),
                restorable: true,
            };
        }
    }
}

async fn open_pane(
    id: PaneId,
    kind: PaneKind,
    conn: Arc<Connection>,
    target: &HostTarget,
    size: (u16, u16),
    tx: tokio::sync::mpsc::Sender<AppEvent>,
    (leftover, opts, log): (Option<Leftover>, ShellOpts, LogSlot),
) -> AppEvent {
    match kind {
        PaneKind::Terminal => open_session(id, conn, target, size, tx, (leftover, log), opts).await,
        PaneKind::Sftp => match shelm_ssh::files::open_sftp(&conn).await {
            Ok(sftp) => {
                let remote_home = shelm_ssh::files::Fs::Remote(sftp.clone()).home().await;
                AppEvent::SftpReady(
                    id,
                    Box::new(SftpReady {
                        conn,
                        sftp,
                        remote_home,
                    }),
                )
            }
            Err(e) => AppEvent::ConnectFailed(
                id,
                format!("failed to open SFTP: {}", shelm_ssh::files::err_text(&e)),
            ),
        },
        PaneKind::Snippet => {
            AppEvent::ConnectFailed(id, "snippet output pane does not open a connection".into())
        }
    }
}

/// Kembalikan mode terminal ke normal sebelum shell baru (aplikasi layar
/// penuh di sesi lama mungkin masih menyalakan alt screen / mouse), lalu
/// beri penanda di scrollback.
const RECONNECT_BANNER: &[u8] = b"\x1b[0m\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?2004l\x1b[?25h\r\n\x1b[2m\xe2\x94\x80\xe2\x94\x80 reconnected \xe2\x94\x80\xe2\x94\x80\x1b[0m\r\n";

async fn open_session(
    id: PaneId,
    conn: Arc<Connection>,
    target: &HostTarget,
    (w, h): (u16, u16),
    tx: tokio::sync::mpsc::Sender<AppEvent>,
    (leftover, log): (Option<Leftover>, LogSlot),
    opts: ShellOpts,
) -> AppEvent {
    match ShellChannel::open(&conn, w, h, &opts).await {
        Ok(shell) => {
            // Pakai emulator lama bila ada, agar scrollback tetap utuh.
            let reused = leftover.and_then(|l| l.take().map(|ch| (l.backend, ch, l.quiet)));
            let (backend, (replies, events)) = match reused {
                Some((backend, chans, quiet)) => {
                    backend.resize(w, h);
                    if !quiet {
                        backend.process(RECONNECT_BANNER);
                        if let Ok(mut g) = log.lock()
                            && let Some(l) = g.as_mut()
                        {
                            let _ = l.note("reconnected");
                        }
                    }
                    (backend, chans)
                }
                None => {
                    let (b, chans) = AlacrittyBackend::new(w, h);
                    (Arc::new(b) as Arc<dyn shelm_term::TerminalBackend>, chans)
                }
            };
            let session = spawn_session(id, backend, shell, (replies, events), tx, log);
            if let Some(cmd) = &target.startup {
                session.send_input(format!("{cmd}\r").into_bytes());
            }
            AppEvent::Connected(id, Box::new(Connected { session, conn }))
        }
        Err(e) => AppEvent::ConnectFailed(id, format!("failed to open shell: {e:#}")),
    }
}
