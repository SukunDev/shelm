//! State dan logika aplikasi: daftar host, tab/pane sesi, modal, prompt koneksi.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{
    Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use futures::StreamExt;
use ratatui::DefaultTerminal;
use ratatui::layout::Rect;
use shelm_core::{ForwardsFile, HostsFile, IdentitiesFile, KeysFile, Paths, SnippetsFile, Vault};
use shelm_ssh::{Prompt, PromptReply, PromptRequest, Prompter};
use shelm_term::TermEvent;
use shelm_term::input::{self, MouseAction};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until};

use crate::actions::{Action, Keymap, Scope};
use crate::copy::CopyState;
use crate::form::{Form, FormAction, FormMode};
use crate::fwd_ui::{FwdPanel, FwdRuntime, Rate};
use crate::hostlist::{HostList, Source, build_entries};
use crate::import_ui::ImportDialog;
use crate::layout::PaneId;
use crate::manage::{ManageKind, Manager};
use crate::prefix::{KeyOutcome, Prefix};
use crate::session::AppEvent;
use crate::snip_ui::SnipPanel;
use crate::tabs::{PaneState, Tab};
use crate::textinput::LineInput;
use crate::vault_ui::{PendingSecret, PromptStage, VaultModal};

/// Interval minimum antar frame (~60 fps).
const FRAME: Duration = Duration::from_millis(16);
const FLASH: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Hosts,
    Tab(usize),
}

pub struct ActivePrompt {
    pub req: PromptRequest,
    pub input: LineInput,
    pub stage: PromptStage,
    /// Simpan rahasia ke vault setelah login berhasil.
    pub save: bool,
    pub error: Option<String>,
    /// Sedang menurunkan kunci vault.
    pub busy: bool,
}

pub enum ConfirmAction {
    Delete(String),
    Quit,
}

/// Alasan bersama saat `settings.toml` rusak dan setelan tidak bisa
/// disimpan (M52).
pub(crate) const SETTINGS_BROKEN: &str = "settings.toml has errors (see shelm.log)";

pub enum Modal {
    Form(Form),
    Manager(Manager),
    Confirm {
        message: String,
        action: ConfirmAction,
    },
    Help,
    Vault(VaultModal),
    VaultPassword(crate::vault_pw::PasswordModal),
    Forwards(FwdPanel),
    // Box: panel snippet jauh lebih besar dari variant lain (M52).
    Snippets(Box<SnipPanel>),
    Import(ImportDialog),
    Workspaces(crate::ws_ui::WsPanel),
    Update(crate::update_ui::UpdatePanel),
    Palette(crate::palette::PalettePanel),
    History(crate::history_ui::HistoryPanel),
    Menu(crate::menu::Menu),
}

/// Cara `App::run` berakhir.
pub enum RunOutcome {
    Quit,
    /// Update terpasang: jalankan binary ini (sesi dipulihkan lewat snapshot).
    Restart(std::path::PathBuf),
}

/// Proses yang memakai terminal sementara TUI dijeda.
enum Foreground {
    Edit(Box<crate::edit::EditJob>),
    Install(Box<crate::updater::Prepared>),
}

pub struct Flash {
    pub text: String,
    pub error: bool,
    pub until: Instant,
}

pub struct App {
    pub(crate) paths: Paths,
    pub(crate) file: HostsFile,
    pub(crate) ids: IdentitiesFile,
    pub(crate) keys: KeysFile,
    pub(crate) forwards: ForwardsFile,
    pub(crate) snippets: SnippetsFile,
    /// Workspace template (M21).
    pub(crate) workspaces: shelm_core::WorkspacesFile,
    /// Nilai variabel snippet terakhir (state).
    pub(crate) snippet_vars: shelm_core::SnippetVarsFile,
    /// Cache specs VPS per host.
    pub(crate) specs: shelm_core::SpecsFile,
    pub(crate) specs_inflight: std::collections::HashSet<String>,
    /// Monitoring live per host (M20), hanya di memori.
    pub(crate) live: HashMap<String, crate::specs_ui::LiveState>,
    pub(crate) live_inflight: std::collections::HashSet<String>,
    /// Kapan terakhir connect ke tiap host.
    pub(crate) recent: shelm_core::RecentFile,
    /// Geometri grid kartu hasil gambar terakhir (navigasi & mouse).
    pub(crate) host_grid: std::cell::RefCell<crate::host_grid::HostGridGeom>,
    /// Area yang bisa diklik di frame terakhir (M53).
    pub(crate) hits: crate::hits::Hits,
    /// Klik terakhir pada area itu (waktu, posisi).
    pub(crate) hit_click: Option<(Instant, (u16, u16))>,
    /// Posisi kursor mouse untuk sorotan hover (M56); `None` setelah mengetik.
    pub(crate) hover: Option<(u16, u16)>,
    /// Baris daftar yang terakhir diklik, untuk klik ganda (M54).
    pub(crate) row_click: Option<(Instant, usize)>,
    /// Klik kartu terakhir (waktu, indeks) untuk klik ganda.
    host_click: Option<(Instant, usize)>,
    /// Dump layar terakhir per pane (dipakai saat alt screen aktif).
    pub(crate) screen_cache: HashMap<PaneId, String>,
    /// Hash isi snapshot terakhir yang ditulis (`Some(0)` = file dihapus).
    pub(crate) snapshot_hash: Option<u64>,
    /// `b` di dialog keluar: jangan pulihkan sesi nanti.
    pub(crate) quit_discard: bool,
    /// Koneksi yang sedang di-probe folder kerjanya.
    pub(crate) cwd_inflight: std::collections::HashSet<usize>,
    /// Status forward yang sedang/pernah dijalankan (per id rule).
    pub(crate) fwd_rt: HashMap<String, FwdRuntime>,
    /// Kecepatan live forward yang berjalan (per id rule).
    pub(crate) fwd_rate: HashMap<String, Rate>,
    /// Auto-start yang menunggu koneksi pertama ke host yang sama (id host →
    /// id rule), agar login hanya sekali.
    pub(crate) fwd_queue: HashMap<String, Vec<String>>,
    pub(crate) list: HostList,
    pub(crate) searching: bool,
    pub(crate) search: LineInput,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) view: View,
    /// Tab terakhir yang dilihat di workspace aktif (tujuan "buka di
    /// split"), atau `spaces::NO_TAB`.
    pub(crate) last_tab: usize,
    /// Workspace yang terbuka (minimal satu) dan yang aktif (M57).
    pub(crate) spaces: Vec<crate::spaces::Space>,
    pub(crate) space: crate::spaces::SpaceId,
    /// Bentuk panel samping: dari `settings.toml`, diubah `^a B` (M60).
    pub(crate) side_mode: crate::side::SideMode,
    pub(crate) next_id: PaneId,
    pub(crate) prompts: VecDeque<ActivePrompt>,
    pub(crate) modal: Option<Modal>,
    /// Wizard host baru (di bawah modal, sehingga dialog vault bisa tampil di atasnya).
    pub(crate) wizard: Option<crate::wizard::HostWizard>,
    pub(crate) prefix: Prefix,
    pub(crate) flash: Option<Flash>,
    /// Copy mode aktif (pane, kursor, seleksi).
    pub(crate) copy: Option<CopyState>,
    /// Seleksi mouse di pane terminal.
    pub(crate) mouse_sel: Option<crate::select::MouseSel>,
    /// Garis pemisah pane yang sedang di-drag dengan mouse.
    pub(crate) sep_drag: Option<crate::layout::SepHit>,
    pub(crate) last_click: Option<crate::select::LastClick>,
    /// Escape sequence OSC 52 yang menunggu ditulis ke host terminal.
    pub(crate) clipboard_out: Vec<String>,
    pub(crate) vault: Vault,
    /// Rahasia yang dicentang "simpan", menunggu login tab berhasil.
    pub(crate) pending_saves: HashMap<PaneId, Vec<PendingSecret>>,
    /// Konteks prompt percobaan otomatis (sambung ulang forward): prompt yang
    /// butuh input user dijawab `Cancel` dan konteksnya dicatat di
    /// `silent_blocked`.
    pub(crate) silent_ctx: std::collections::HashSet<u64>,
    pub(crate) silent_blocked: std::collections::HashSet<u64>,
    /// Keyring OS (M43): pengambilan kunci sedang berjalan / sudah gagal
    /// sekali (peringatan tidak diulang).
    pub(crate) keyring_busy: bool,
    /// Riwayat monitoring (M47): rata-rata menit berjalan per host, dan cache
    /// titik dari disk untuk tampilan (menit dibaca, titik).
    pub(crate) metrics_acc: HashMap<String, crate::specs_ui::MinuteAcc>,
    pub(crate) metrics_view:
        std::cell::RefCell<HashMap<String, (u32, Vec<shelm_core::metrics::Point>)>>,
    /// Record riwayat koneksi yang masih terbuka per pane (M46).
    pub(crate) history_open: crate::history_ui::OpenHistory,
    pub(crate) keyring_warned: bool,
    /// File siap dibuka di `$EDITOR` pada iterasi event loop berikutnya.
    pub(crate) pending_editor: Option<Box<crate::edit::EditJob>>,
    /// Paket update yang menunggu dipasang lewat package manager (M22).
    pub(crate) pending_install: Option<Box<crate::updater::Prepared>>,
    /// Set saat user memilih restart setelah update.
    pub(crate) restart_to: Option<std::path::PathBuf>,
    pub(crate) settings: shelm_core::SettingsFile,
    /// `settings.toml` gagal dibaca: jangan menimpanya dengan setelan bawaan
    /// (isi user, termasuk `[keys]`, bisa hilang).
    pub(crate) settings_broken: bool,
    /// Path binary saat start (M22). Setelah update terpasang, binary lama
    /// sudah terhapus/terganti, jadi path dicatat di awal.
    pub(crate) exe_path: Option<std::path::PathBuf>,
    pub(crate) update_cache: shelm_core::update::UpdateCache,
    /// Cek update sedang berjalan.
    pub(crate) update_inflight: bool,
    /// Editor sedang berjalan (terminal diserahkan).
    pub(crate) editing: bool,
    /// Pane yang sedang login ulang mewakili grupnya (pane → id grup).
    pub(crate) reconnect_leaders: HashMap<PaneId, usize>,
    pub(crate) tx: mpsc::Sender<AppEvent>,
    rx: mpsc::Receiver<AppEvent>,
    prompt_rx: mpsc::Receiver<PromptRequest>,
    pub(crate) prompter: Prompter,
    pub(crate) screen: (u16, u16),
    next_frame: Option<Instant>,
    last_draw: Instant,
    pub(crate) quit: bool,
}

/// Hapus session log dan hasil snippet yang lebih tua dari `age` di thread
/// terpisah, agar start tidak tertahan oleh folder log yang besar (M29).
fn spawn_log_cleanup(paths: &shelm_core::Paths, age: std::time::Duration) {
    use shelm_core::cleanup::prune_old;
    let dirs = [
        (paths.session_logs_dir(), "log"),
        (paths.snippet_runs_dir(), "txt"),
    ];
    std::thread::spawn(move || {
        let now = std::time::SystemTime::now();
        for (dir, ext) in dirs {
            let r = prune_old(&dir, ext, age, now);
            if r.files > 0 {
                tracing::info!(
                    files = r.files,
                    bytes = r.bytes,
                    dir = %dir.display(),
                    "file lama dihapus"
                );
            }
        }
    });
}

/// Shift+Enter atau Alt+Enter: connect ke split, bukan tab baru (M24).
/// Alt+Enter untuk terminal yang mengirim Shift+Enter sebagai Enter biasa.
fn split_enter(k: &KeyEvent) -> bool {
    k.code == KeyCode::Enter
        && k.modifiers
            .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT)
}

impl App {
    pub fn new(paths: Paths, screen: (u16, u16)) -> Result<Self> {
        let file = HostsFile::load(&paths.hosts_file())?;
        let vault = Vault::open(&paths.vault_file())?;
        let ids = IdentitiesFile::load(&paths.identities_file())?;
        let forwards = ForwardsFile::load(&paths.forwards_file())?;
        let snippets = SnippetsFile::load(&paths.snippets_file())?;
        let workspaces = shelm_core::WorkspacesFile::load(&paths.workspaces_file())?;
        // Setelan rusak tidak boleh membuat shelm gagal dibuka, tapi user
        // perlu tahu (flash saat start).
        let mut startup_warn = Vec::new();
        let mut settings_broken = false;
        let settings = match shelm_core::SettingsFile::load(&paths.settings_file()) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("settings.toml: {e:#}");
                startup_warn.push(format!("{e}; using default settings (see shelm.log)"));
                settings_broken = true;
                Default::default()
            }
        };
        // Setelan rusak: jangan hapus apa pun (bisa jadi user memilih 0).
        if !settings_broken && let Some(age) = settings.log_retention() {
            spawn_log_cleanup(&paths, age);
        }
        let (keymap, key_warn) = Keymap::build(&settings.keys);
        startup_warn.extend(key_warn);
        // Warna antarmuka (M50), sebelum layar pertama digambar.
        let (theme, theme_warn) =
            crate::ui::theme::from_settings(settings.theme.as_deref(), settings.accent.as_deref());
        crate::ui::theme::set(theme);
        startup_warn.extend(theme_warn);
        let (side_mode, side_warn) =
            crate::side::SideMode::from_settings(settings.sidebar.as_deref());
        startup_warn.extend(side_warn);
        let update_cache = shelm_core::update::UpdateCache::load(&paths.update_file());
        let snippet_vars = shelm_core::SnippetVarsFile::load(&paths.snippet_vars_file());
        let specs = shelm_core::SpecsFile::load(&paths.specs_file());
        let recent = shelm_core::RecentFile::load(&paths.recent_file());
        let keys = KeysFile::load(&paths.keys_file())?;
        let (tx, rx) = mpsc::channel(256);
        let (prompt_tx, prompt_rx) = mpsc::channel(16);
        let mut app = Self {
            paths,
            file,
            ids,
            keys,
            forwards,
            snippets,
            snippet_vars,
            workspaces,
            specs,
            specs_inflight: Default::default(),
            live: HashMap::new(),
            live_inflight: Default::default(),
            recent,
            host_grid: Default::default(),
            hits: Default::default(),
            hit_click: None,
            row_click: None,
            hover: None,
            host_click: None,
            screen_cache: HashMap::new(),
            snapshot_hash: None,
            quit_discard: false,
            cwd_inflight: Default::default(),
            fwd_rt: HashMap::new(),
            fwd_rate: HashMap::new(),
            fwd_queue: HashMap::new(),
            list: HostList::default(),
            searching: false,
            search: LineInput::default(),
            tabs: Vec::new(),
            view: View::Hosts,
            last_tab: crate::spaces::NO_TAB,
            spaces: vec![crate::spaces::Space::main()],
            space: 0,
            side_mode,
            next_id: 1,
            prompts: VecDeque::new(),
            modal: None,
            wizard: None,
            prefix: Prefix::new(keymap),
            flash: None,
            copy: None,
            mouse_sel: None,
            sep_drag: None,
            last_click: None,
            clipboard_out: Vec::new(),
            vault,
            pending_saves: HashMap::new(),
            reconnect_leaders: HashMap::new(),
            silent_ctx: Default::default(),
            silent_blocked: Default::default(),
            keyring_busy: false,
            history_open: Default::default(),
            metrics_acc: HashMap::new(),
            metrics_view: Default::default(),
            keyring_warned: false,
            pending_editor: None,
            pending_install: None,
            restart_to: None,
            settings,
            settings_broken,
            exe_path: crate::updater::current_exe().ok(),
            update_cache,
            update_inflight: false,
            editing: false,
            tx,
            rx,
            prompt_rx,
            prompter: Prompter::new(prompt_tx),
            screen,
            next_frame: Some(Instant::now()),
            last_draw: Instant::now(),
            quit: false,
        };
        app.reload_entries(None);
        if let Some(first) = startup_warn.first() {
            for w in &startup_warn {
                tracing::warn!("settings.toml: {w}");
            }
            let more = startup_warn.len() - 1;
            let text = if more == 0 {
                format!("settings.toml: {first}")
            } else {
                format!("settings.toml: {first} (+{more} more in shelm.log)")
            };
            app.flash(text, true);
        }
        Ok(app)
    }

    pub(crate) fn reload_entries(&mut self, keep: Option<Source>) {
        let mut entries = build_entries(&self.file, &self.ids);
        for e in &mut entries {
            e.last_used = self.recent.hosts.get(e.source.id()).copied();
            crate::hostlist::attach_key_cert(&mut e.target, &self.keys);
            for j in &mut e.target.jumps {
                crate::hostlist::attach_key_cert(j, &self.keys);
            }
        }
        self.list.set_entries(entries, keep);
    }

    /// Area isi: di bawah tab bar, di kanan panel samping.
    pub(crate) fn pane(&self) -> Rect {
        let m = self.main_area();
        Rect::new(m.x, m.y + 1, m.width, m.height - 1)
    }

    pub(crate) fn schedule(&mut self) {
        if self.next_frame.is_none() {
            self.next_frame = Some((self.last_draw + FRAME).max(Instant::now()));
        }
    }

    pub(crate) fn flash(&mut self, text: impl Into<String>, error: bool) {
        self.flash = Some(Flash {
            text: text.into(),
            error,
            until: Instant::now() + FLASH,
        });
    }

    pub async fn run(mut self, terminal: &mut DefaultTerminal) -> Result<RunOutcome> {
        let mut input = Some(EventStream::new());
        // Proses foreground (editor, package manager) yang sedang berjalan:
        // input dilepas dan layar tidak digambar, tapi event sesi, forward,
        // dan SFTP tetap diproses.
        let mut editor: Option<(Foreground, crate::edit::EditorRun)> = None;
        let mut _sigint = None;
        let mut lock_tick = tokio::time::interval(Duration::from_secs(30));
        let mut transfer_tick = tokio::time::interval(Duration::from_millis(150));
        // Tick kesehatan: forward yang putus, pane SFTP yang putus, dan
        // hitungan mundur sambung ulang.
        let mut health_tick = tokio::time::interval(Duration::from_secs(1));
        // Snapshot sesi berkala (menutup kasus crash / terminal ditutup paksa)
        // dan probe folder kerja shell.
        let mut snapshot_tick = tokio::time::interval(Duration::from_secs(5));
        let mut cwd_tick = tokio::time::interval(Duration::from_secs(10));
        // Cek update selama shelm terbuka (M23); tick pertama dilewati karena
        // start_auto_check sudah dipanggil saat start.
        let every = crate::update_ui::update_tick_interval();
        let mut update_tick = tokio::time::interval_at(Instant::now() + every, every);
        let mut live_tick = tokio::time::interval(crate::specs_ui::LIVE_INTERVAL);
        live_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Riwayat koneksi: buang record lama (M46).
        self.history_compact();
        // Riwayat monitoring host yang sudah dihapus (M47).
        self.metrics_prune();
        // Keyring OS (M43) lebih dulu: sesi yang dipulihkan bisa butuh vault.
        self.keyring_fetch();
        self.restore_session();
        self.autostart_forwards();
        self.start_auto_check();
        while !self.quit {
            let next: Option<(Foreground, crate::edit::EditorRun)> = if editor.is_some() {
                None
            } else if let Some(job) = self.pending_editor.take() {
                let run = crate::edit::spawn_editor(&job.local);
                Some((Foreground::Edit(job), run))
            } else if let Some(prep) = self.pending_install.take() {
                let tool = prep.kind.tool().unwrap_or("package manager");
                crate::update_ui::install_command(&prep).map(|argv| {
                    (
                        Foreground::Install(prep),
                        crate::update_ui::spawn_install(argv, tool),
                    )
                })
            } else {
                None
            };
            if let Some((fg, run)) = next {
                // Ctrl+C di proses yang tidak memakai raw mode jangan sampai
                // mematikan shelm.
                if _sigint.is_none() {
                    _sigint =
                        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
                            .ok();
                }
                input = None;
                crate::termmode::suspend();
                if let Foreground::Install(prep) = &fg {
                    crate::update_ui::print_install_banner(prep);
                }
                editor = Some((fg, run));
                self.editing = true;
            }
            let frame_at = self.next_frame.filter(|_| editor.is_none());
            let flash_at = self.flash.as_ref().map(|f| f.until);
            tokio::select! {
                ev = async { input.as_mut().expect("input active").next().await }, if input.is_some() => match ev {
                    Some(Ok(ev)) => self.on_event(ev),
                    Some(Err(e)) => return Err(e.into()),
                    None => break,
                },
                status = async { (&mut editor.as_mut().expect("editor active").1).await }, if editor.is_some() => {
                    let (fg, _) = editor.take().expect("editor active");
                    self.editing = false;
                    crate::termmode::resume()?;
                    terminal.clear()?;
                    input = Some(EventStream::new());
                    if let Ok((w, h)) = crossterm::terminal::size() {
                        self.on_event(Event::Resize(w, h));
                    }
                    match fg {
                        Foreground::Edit(job) => self.finish_edit(job, status),
                        Foreground::Install(prep) => self.finish_install(&prep, status),
                    }
                    self.schedule();
                },
                Some(ev) = self.rx.recv() => self.on_app_event(ev),
                Some(req) = self.prompt_rx.recv() => {
                    self.on_prompt_request(req);
                    self.schedule();
                }
                _ = transfer_tick.tick(), if self.any_transfer_running() || self.any_snippet_running() || self.update_downloading() => {
                    if self.active_tab().is_some() {
                        self.schedule();
                    }
                }
                _ = health_tick.tick(), if self.needs_health_tick() => {
                    let fwd = self.check_forwards();
                    let panes = self.reconnect_tick();
                    if fwd || panes || matches!(self.modal, Some(Modal::Forwards(_))) {
                        self.schedule();
                    }
                }
                _ = snapshot_tick.tick() => self.save_snapshot(),
                _ = cwd_tick.tick() => self.cwd_probe_tick(),
                _ = live_tick.tick() => self.live_tick(),
                _ = update_tick.tick() => self.start_auto_check(),
                _ = lock_tick.tick() => {
                    self.auto_lock_tick();
                    self.schedule();
                }
                _ = sleep_until(flash_at.unwrap_or_else(Instant::now)), if flash_at.is_some() => {
                    self.flash = None;
                    self.schedule();
                }
                _ = sleep_until(frame_at.unwrap_or_else(Instant::now)), if frame_at.is_some() => {
                    self.next_frame = None;
                    if let Some(tab) = self.active_tab() {
                        for p in &tab.panes {
                            if let PaneState::Live { session, .. } = &p.state {
                                session.clear_dirty();
                            }
                        }
                    }
                    terminal.draw(|f| self.draw(f))?;
                    self.last_draw = Instant::now();
                    if !self.clipboard_out.is_empty() {
                        use std::io::Write;
                        let mut out = std::io::stdout();
                        for seq in self.clipboard_out.drain(..) {
                            let _ = out.write_all(seq.as_bytes());
                        }
                        let _ = out.flush();
                    }
                }
            }
        }
        // Simpan sebelum koneksi diputus, selagi isi layar masih ada.
        if self.quit_discard {
            self.discard_snapshot();
        } else {
            self.save_snapshot();
        }
        self.shutdown().await;
        Ok(match self.restart_to.take() {
            Some(exe) => RunOutcome::Restart(exe),
            None => RunOutcome::Quit,
        })
    }

    fn on_app_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::Dirty(id) => {
                if self.on_dirty(id) {
                    self.schedule();
                }
            }
            AppEvent::Term(id, ev) => {
                if let Some(p) = self.pane_mut(id) {
                    match ev {
                        TermEvent::Title(t) => {
                            if let Some(cwd) = crate::snapshot::title_cwd(&t) {
                                p.set_cwd(cwd, crate::tabs::CwdSource::Title);
                            }
                            p.title = Some(t);
                        }
                        TermEvent::Cwd(cwd) => p.set_cwd(cwd, crate::tabs::CwdSource::Osc7),
                        TermEvent::ResetTitle => p.title = None,
                        TermEvent::Bell => {}
                        TermEvent::Clipboard(text) => self.copy_to_clipboard(&text),
                    }
                    self.schedule();
                }
            }
            AppEvent::Closed(id, status, lost) => {
                self.on_closed(id, status, lost);
                self.save_snapshot();
                self.schedule();
            }
            AppEvent::Connected(id, c) => {
                self.on_connected(id, *c);
                self.schedule();
            }
            AppEvent::ConnectFailed(id, err) => {
                self.on_connect_failed(id, err);
                self.schedule();
            }
            AppEvent::SftpReady(id, ready) => {
                self.on_sftp_ready(id, *ready);
                self.schedule();
            }
            AppEvent::Sftp(id, ev) => {
                self.on_sftp_event(id, ev);
                self.schedule();
            }
            AppEvent::Snippet(id, ev) => {
                self.on_snippet_event(id, ev);
                self.schedule();
            }
            AppEvent::Forward(fid, res) => {
                self.on_forward_result(fid, *res);
                self.schedule();
            }
            AppEvent::ConnUp(host, conn) => self.on_conn_up(host, conn),
            AppEvent::Cwds(key, found) => self.on_cwds(key, found),
            AppEvent::Specs(host, specs) => {
                self.on_specs(host, *specs);
                self.schedule();
            }
            AppEvent::Update(ev) => {
                self.on_update_event(ev);
                self.schedule();
            }
            AppEvent::Live(host, res) => {
                self.on_live(host, res);
                if self.view == View::Hosts {
                    self.schedule();
                }
            }
            AppEvent::VaultRekey(result) => {
                self.on_vault_rekey(result);
                self.schedule();
            }
            AppEvent::VaultKey(purpose, result) => {
                self.on_vault_key(purpose, result);
                self.schedule();
            }
            AppEvent::Keyring(ev) => {
                self.on_keyring(ev);
                self.schedule();
            }
        }
    }

    /// Tick 1 detik hanya perlu bila ada forward, pane SFTP, atau pane yang
    /// menunggu sambung ulang.
    fn needs_health_tick(&self) -> bool {
        !self.fwd_rt.is_empty()
            || self
                .tabs
                .iter()
                .flat_map(|t| &t.panes)
                .any(|p| matches!(p.state, PaneState::Sftp(_) | PaneState::Lost(_)))
    }

    /// Prompt, dialog, atau wizard sedang menutupi layar.
    fn overlay_open(&self) -> bool {
        !self.prompts.is_empty() || self.modal.is_some() || self.wizard.is_some()
    }

    pub(crate) fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                self.hover = None;
                self.on_key(k)
            }
            Event::Key(_) => return,
            Event::Paste(text) => self.on_paste(&text),
            Event::Mouse(m) => {
                // Gerakan tanpa tombol hanya menggambar ulang bila sorotan
                // berubah, tetapi tetap diteruskan ke aplikasi di server.
                let moved = m.kind == MouseEventKind::Moved;
                if moved && self.hover_to(m.column, m.row) {
                    self.schedule();
                }
                if self.overlay_open() {
                    // Klik tidak boleh tembus ke bawah dialog, dan drag yang
                    // terpotong dialog tidak dilanjutkan.
                    self.sep_drag = None;
                    self.mouse_sel = None;
                }
                // Dialog dibuka atau ditutup sejak frame terakhir: peta klik
                // belum sesuai layar, jadi event ini dilewati.
                if self.overlay_open() != self.hits.borrow().layered() {
                    return;
                }
                if self.overlay_open() {
                    if self.hit_mouse(&m) {
                        self.schedule();
                    }
                    return;
                }
                if self.hit_mouse(&m) {
                    self.schedule();
                    return;
                }
                if self.view == View::Hosts {
                    if !self.host_mouse(&m) {
                        return;
                    }
                } else {
                    if self.separator_mouse(&m) {
                        self.schedule();
                        return;
                    }
                    // Event mouse ke pane di bawah kursor; klik memindah fokus.
                    let rects = self.visible_rects();
                    // Drag seleksi tetap milik pane asalnya walau kursor keluar.
                    let dragging = self
                        .mouse_sel
                        .as_ref()
                        .filter(|s| s.dragging)
                        .and_then(|s| rects.iter().find(|(id, _)| *id == s.pane).copied());
                    let hit = dragging.or_else(|| {
                        rects.into_iter().find(|(_, r)| {
                            m.column >= r.x
                                && m.column < r.right()
                                && m.row >= r.y
                                && m.row < r.bottom()
                        })
                    });
                    let Some((id, r)) = hit else { return };
                    if matches!(m.kind, MouseEventKind::Down(MouseButton::Left)) {
                        self.focus_pane(id);
                        self.mouse_sel = None;
                    }
                    let is_sftp = self
                        .active_tab()
                        .and_then(|t| t.pane(id))
                        .is_some_and(|p| matches!(p.state, PaneState::Sftp(_)));
                    if is_sftp {
                        if moved {
                            return;
                        }
                        if m.kind == MouseEventKind::Down(MouseButton::Right) {
                            self.open_sftp_menu(id, (m.column, m.row));
                        } else {
                            self.sftp_mouse(id, &m);
                        }
                        self.schedule();
                        return;
                    }
                    if self.copy.is_none() && self.mouse_select(&m, id, r) {
                        self.schedule();
                        return;
                    }
                    let session = self
                        .active_tab()
                        .and_then(|t| t.pane(id))
                        .and_then(|p| p.session());
                    if let Some(s) = session {
                        match input::encode_mouse(
                            &m,
                            (r.x, r.y, r.width, r.height),
                            &s.backend.input_mode(),
                        ) {
                            MouseAction::Send(b) => s.send_input(b),
                            MouseAction::Scroll(d) => s.backend.scroll(d),
                            MouseAction::None => {}
                        }
                    }
                    if moved {
                        return;
                    }
                }
            }
            Event::FocusGained | Event::FocusLost => {
                let gained = matches!(ev, Event::FocusGained);
                if !gained && self.hover.take().is_some() {
                    self.schedule();
                }
                if let Some(s) = self.live_session()
                    && let Some(b) = input::encode_focus(gained, &s.backend.input_mode())
                {
                    s.send_input(b);
                }
                return;
            }
            Event::Resize(w, h) => {
                self.screen = (w, h);
                self.hover = None;
                self.relayout();
            }
        }
        self.schedule();
    }

    fn on_paste(&mut self, text: &str) {
        let line: String = text.lines().next().unwrap_or("").to_string();
        let insert = |inp: &mut LineInput| {
            for c in line.chars() {
                inp.handle_key(&KeyEvent::from(KeyCode::Char(c)));
            }
        };
        if let Some(p) = self.prompts.front_mut() {
            insert(&mut p.input);
        } else if self.modal.is_none() && self.wizard.is_some() {
            self.wizard_paste(text);
        } else if let Some(Modal::Form(f)) = &mut self.modal {
            let focus = f.focus;
            insert(&mut f.fields[focus]);
        } else if let Some(Modal::Manager(Manager { form: Some(f), .. })) = &mut self.modal {
            let focus = f.focus;
            insert(&mut f.fields[focus]);
        } else if let Some(Modal::Forwards(FwdPanel { form: Some(f), .. })) = &mut self.modal {
            let focus = f.focus;
            insert(&mut f.fields[focus]);
        } else if let Some(Modal::Workspaces(crate::ws_ui::WsPanel { form: Some(f), .. })) =
            &mut self.modal
        {
            let focus = f.focus;
            insert(&mut f.fields[focus]);
        } else if let Some(Modal::Palette(p)) = &mut self.modal {
            insert(&mut p.input);
            p.selected = 0;
        } else if let Some(Modal::History(p)) = &mut self.modal {
            insert(&mut p.filter);
            p.selected = 0;
        } else if let Some(Modal::Snippets(p)) = &mut self.modal {
            match (&mut p.form, &mut p.vars) {
                (Some(f), _) => {
                    let focus = f.focus;
                    insert(&mut f.fields[focus]);
                }
                (None, Some(v)) => {
                    let focus = v.focus;
                    insert(&mut v.inputs[focus]);
                }
                (None, None) if p.filtering => insert(&mut p.filter),
                (None, None) => {}
            }
        } else if let Some(Modal::VaultPassword(m)) = &mut self.modal {
            let focus = m.focus;
            insert(&mut m.fields[focus]);
        } else if let Some(Modal::Vault(m)) = &mut self.modal {
            let field = if m.focus == 0 {
                &mut m.master
            } else {
                &mut m.confirm
            };
            insert(field);
        } else if self.modal.is_some() {
        } else if self.view == View::Hosts {
            if self.searching {
                insert(&mut self.search);
                let q = self.search.text().to_string();
                self.list.set_query(&q);
            }
        } else if let Some(p) = self.active_tab().and_then(|t| t.focused())
            && matches!(p.state, PaneState::Sftp(_))
        {
            let id = p.id;
            self.sftp_paste(id, text);
        } else {
            self.send_to_active(|s| Some(input::encode_paste(text, &s.backend.input_mode())));
        }
    }

    pub(crate) fn on_key(&mut self, k: KeyEvent) {
        // Ketikan apa pun menghapus sorotan seleksi mouse.
        self.mouse_sel = None;
        if !self.prompts.is_empty() {
            self.prompt_key(k);
        } else if self.modal.is_some() {
            self.modal_key(k);
        } else if self.wizard.is_some() {
            self.wizard_key(k);
        } else {
            match self.view {
                View::Hosts => self.hosts_key(k),
                View::Tab(i) => self.tab_key(i, k),
            }
        }
    }

    fn prompt_key(&mut self, k: KeyEvent) {
        let Some(p) = self.prompts.front_mut() else {
            return;
        };
        let reply = match &p.req.prompt {
            Prompt::UnknownHostKey { .. } => match k.code {
                KeyCode::Char('y') | KeyCode::Enter => PromptReply::Accept { save: true },
                KeyCode::Char('o') => PromptReply::Accept { save: false },
                KeyCode::Char('n') | KeyCode::Esc => PromptReply::Cancel,
                _ => return,
            },
            _ => {
                self.secret_prompt_key(k);
                return;
            }
        };
        if let Some(p) = self.prompts.pop_front() {
            let _ = p.req.reply.send(reply);
        }
    }

    fn modal_key(&mut self, k: KeyEvent) {
        match &mut self.modal {
            Some(Modal::Form(form)) => match form.handle_key(&k) {
                FormAction::Submit => self.save_form(),
                FormAction::Cancel => self.modal = None,
                FormAction::None => {}
            },
            Some(Modal::Confirm { .. }) => match k.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    if let Some(Modal::Confirm { action, .. }) = self.modal.take() {
                        match action {
                            ConfirmAction::Delete(id) => self.delete_host(&id),
                            ConfirmAction::Quit => self.quit = true,
                        }
                    }
                }
                // `d` = discard; `b` (buang) tetap diterima sebagai alias lama.
                KeyCode::Char('d' | 'b')
                    if matches!(
                        self.modal,
                        Some(Modal::Confirm {
                            action: ConfirmAction::Quit,
                            ..
                        })
                    ) =>
                {
                    self.modal = None;
                    self.quit_discard = true;
                    self.quit = true;
                }
                KeyCode::Char('n') | KeyCode::Esc => self.modal = None,
                _ => {}
            },
            Some(Modal::Help) => self.modal = None,
            Some(Modal::Vault(_)) => self.vault_modal_key(k),
            Some(Modal::VaultPassword(_)) => self.password_modal_key(k),
            Some(Modal::Manager(_)) => self.manager_key(k),
            Some(Modal::Forwards(_)) => self.forwards_key(k),
            Some(Modal::Workspaces(_)) => self.workspaces_key(k),
            Some(Modal::Update(_)) => self.update_key(k),
            Some(Modal::Snippets(_)) => self.snippets_key(k),
            Some(Modal::Import(_)) => self.import_key(k),
            Some(Modal::Palette(_)) => self.palette_key(k),
            Some(Modal::History(_)) => self.history_key(k),
            Some(Modal::Menu(_)) => self.menu_key(k),
            None => {}
        }
    }

    fn hosts_key(&mut self, k: KeyEvent) {
        if self.searching {
            match k.code {
                KeyCode::Esc => {
                    self.search.clear();
                    self.list.set_query("");
                    self.searching = false;
                }
                KeyCode::Enter => {
                    self.searching = false;
                    if split_enter(&k) {
                        self.connect_selected_split();
                    } else {
                        self.connect_selected();
                    }
                    // Bersihkan filter tapi tetap pada host yang dipilih.
                    let keep = self.list.selected_entry().map(|e| e.source.clone());
                    self.search.clear();
                    self.list.set_query("");
                    if let Some(src) = keep {
                        self.list.select_source(&src);
                    }
                }
                KeyCode::Down => self.list.move_by(1),
                KeyCode::Up => self.list.move_by(-1),
                _ => {
                    self.search.handle_key(&k);
                    let q = self.search.text().to_string();
                    self.list.set_query(&q);
                }
            }
            return;
        }
        let k = match self.prefix.on_key(k) {
            KeyOutcome::Forward(k) => k,
            other => {
                self.global_prefix(other);
                return;
            }
        };
        use crate::host_grid::Nav;
        // Tombol tetap: navigasi dan pindah tab (lihat `actions`).
        match k.code {
            KeyCode::Char('j') | KeyCode::Down => return self.grid_nav(Nav::Down, 1),
            KeyCode::Char('k') | KeyCode::Up => return self.grid_nav(Nav::Up, 1),
            KeyCode::Char('h') | KeyCode::Left => return self.grid_nav(Nav::Left, 1),
            KeyCode::Char('l') | KeyCode::Right => return self.grid_nav(Nav::Right, 1),
            KeyCode::PageDown => return self.grid_nav(Nav::Down, self.grid_page()),
            KeyCode::PageUp => return self.grid_nav(Nav::Up, self.grid_page()),
            KeyCode::Char('g') | KeyCode::Home => return self.list.select_first(),
            KeyCode::Char('G') | KeyCode::End => return self.list.select_last(),
            KeyCode::Tab if self.last_tab < self.tabs.len() => {
                return self.show_tab(self.last_tab);
            }
            KeyCode::Char(c @ '1'..='9') => return self.goto_tab(c as usize - '0' as usize),
            KeyCode::Esc if !self.list.query().is_empty() => {
                self.search.clear();
                self.list.set_query("");
                return;
            }
            _ => {}
        }
        if let Some(action) = self.prefix.keymap().get(Scope::Hosts, &k) {
            self.run_action(action);
        }
    }

    /// Jalankan aksi dari tabel aksi (tombol daftar host, prefix, palette).
    pub(crate) fn run_action(&mut self, action: Action) {
        if let Some(outcome) = action.outcome() {
            return self.global_prefix(outcome);
        }
        match action {
            Action::Connect => self.connect_selected(),
            Action::ConnectSplit => self.connect_selected_split(),
            Action::SftpTab => {
                if let Some(entry) = self.selected_for_connect() {
                    self.sftp_in_new_tab(&entry);
                }
            }
            Action::Search => {
                self.view = View::Hosts;
                self.searching = true;
            }
            Action::NewHost => self.open_wizard(),
            Action::EditHost => self.edit_selected(),
            Action::DeleteHost => self.confirm_delete(),
            Action::Identities => self.open_manager(ManageKind::Identities),
            Action::Groups => self.open_manager(ManageKind::Groups),
            Action::Import => self.open_import(),
            Action::ToggleVault => self.toggle_vault(),
            Action::KeyringRemember => self.keyring_remember(),
            Action::KeyringForget => self.keyring_forget(),
            Action::History => self.open_history(),
            Action::ThemeDefault => self.switch_theme("default"),
            Action::ThemeLight => self.switch_theme("light"),
            Action::ThemeHighContrast => self.switch_theme("high-contrast"),
            Action::ChangePassword => self.open_password_modal(),
            Action::FilterNext => self.list.cycle_filter(1),
            Action::FilterPrev => self.list.cycle_filter(-1),
            Action::ToggleSort => self.list.toggle_sort(),
            _ => {}
        }
    }

    /// Perintah prefix yang berlaku di semua view.
    fn global_prefix(&mut self, outcome: KeyOutcome) {
        match outcome {
            KeyOutcome::Quit => self.request_quit(),
            KeyOutcome::Hosts => self.view = View::Hosts,
            KeyOutcome::GotoTab(n) => self.goto_tab(n),
            KeyOutcome::NextTab => self.cycle(1),
            KeyOutcome::PrevTab => self.cycle(-1),
            KeyOutcome::ClosePane => self.close_focused_pane(),
            KeyOutcome::CloseTab => {
                if let View::Tab(i) = self.view {
                    self.close_tab(i);
                }
            }
            KeyOutcome::Split(dir) => self.split_focused(dir),
            KeyOutcome::FocusPane(dir) => self.focus_dir(dir),
            KeyOutcome::Resize(dir) => self.resize_focused(dir),
            KeyOutcome::Equalize => self.equalize_panes(),
            KeyOutcome::Zoom => self.toggle_zoom(),
            KeyOutcome::Broadcast => self.toggle_broadcast(),
            KeyOutcome::ToggleLog => self.toggle_log(),
            KeyOutcome::CopyMode => self.enter_copy_mode(),
            KeyOutcome::Sftp => self.sftp_beside(),
            KeyOutcome::Forwards => self.open_forwards(),
            KeyOutcome::Workspaces => self.open_workspaces(),
            KeyOutcome::NextWorkspace => self.cycle_space(1),
            KeyOutcome::PrevWorkspace => self.cycle_space(-1),
            KeyOutcome::NewWorkspace => self.open_new_space(),
            KeyOutcome::Sidebar => self.cycle_sidebar(),
            KeyOutcome::Update => self.open_update(),
            KeyOutcome::Snippets => self.open_snippets(),
            KeyOutcome::Help => self.modal = Some(Modal::Help),
            KeyOutcome::Palette => self.open_palette(),
            KeyOutcome::ScrollPageUp | KeyOutcome::ScrollPageDown => {
                if let Some(s) = self.live_session() {
                    let page = (self.pane().height as i32 / 2).max(1);
                    let d = if outcome == KeyOutcome::ScrollPageUp {
                        page
                    } else {
                        -page
                    };
                    s.backend.scroll(d);
                }
            }
            KeyOutcome::SendBytes(b) => self.send_to_active(|_| Some(b.clone())),
            KeyOutcome::Forward(_) | KeyOutcome::Consumed => {}
        }
    }

    /// Drag garis pemisah untuk mengubah ukuran pane. `true` bila event
    /// mouse dipakai di sini.
    fn separator_mouse(&mut self, m: &crossterm::event::MouseEvent) -> bool {
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.sep_drag = self.separator_at(m.column, m.row);
                self.sep_drag.is_some()
            }
            MouseEventKind::Drag(MouseButton::Left) => match self.sep_drag.take() {
                Some(hit) => {
                    self.drag_separator(&hit, m.column, m.row);
                    self.sep_drag = Some(hit);
                    true
                }
                None => false,
            },
            MouseEventKind::Up(MouseButton::Left) => self.sep_drag.take().is_some(),
            _ => false,
        }
    }

    fn tab_key(&mut self, i: usize, k: KeyEvent) {
        if self.copy.is_some() {
            self.copy_mode_key(k);
            return;
        }
        let k = match self.prefix.on_key(k) {
            KeyOutcome::Forward(k) => k,
            other => {
                self.global_prefix(other);
                return;
            }
        };
        let Some(pane) = self.tabs.get(i).and_then(Tab::focused) else {
            return;
        };
        let id = pane.id;
        match &pane.state {
            PaneState::Live { .. } => {
                self.send_to_active(|s| input::encode_key(&k, &s.backend.input_mode()))
            }
            PaneState::Connecting => {
                if k.code == KeyCode::Esc {
                    self.close_pane(i, id);
                }
            }
            PaneState::Sftp(_) => self.sftp_key(id, k),
            PaneState::Snippet(_) => self.snippet_pane_key(id, k),
            PaneState::Lost(_) => self.lost_key(i, id, k.code),
            PaneState::Ended { .. } => match k.code {
                KeyCode::Char('r') => self.reconnect(id),
                KeyCode::Char('x') | KeyCode::Enter => self.close_pane(i, id),
                KeyCode::Esc => self.view = View::Hosts,
                _ => {}
            },
        }
    }

    fn request_quit(&mut self) {
        let open = self.open_pane_count();
        let fwd = self.running_forwards();
        let what = match (open, fwd) {
            (0, 0) => {
                self.quit = true;
                return;
            }
            (n, 0) => crate::plural(n, "active session", ""),
            (0, f) => crate::plural(f, "running forward", ""),
            (n, f) => format!(
                "{}, {}",
                crate::plural(n, "active session", ""),
                crate::plural(f, "running forward", "")
            ),
        };
        self.modal = Some(Modal::Confirm {
            message: if open > 0 {
                format!("Close {what} and quit? Sessions are restored on next launch.")
            } else {
                format!("Close {what} and quit?")
            },
            action: ConfirmAction::Quit,
        });
    }

    /// Entri terpilih yang siap di-connect (menampilkan error/peringatan).
    fn selected_for_connect(&mut self) -> Option<crate::hostlist::Entry> {
        let entry = self.list.selected_entry().cloned()?;
        if let Some(e) = &entry.error {
            self.flash(format!("Failed to connect: {e}"), true);
            return None;
        }
        if let Some(w) = &entry.warning {
            self.flash(w.clone(), false);
        }
        Some(entry)
    }

    pub(crate) fn connect_selected_pub(&mut self) {
        self.connect_selected();
    }

    fn connect_selected(&mut self) {
        if let Some(entry) = self.selected_for_connect() {
            self.connect_in_new_tab(&entry);
        }
    }

    fn connect_selected_split(&mut self) {
        if let Some(entry) = self.selected_for_connect() {
            self.connect_in_split(&entry);
        }
    }

    fn edit_selected(&mut self) {
        let Some(entry) = self.list.selected_entry() else {
            return;
        };
        let mode = FormMode::Edit(entry.source.id().to_string());
        let form = Form::host(&entry.host, &self.file, &self.ids, mode).with_key_names(&self.keys);
        self.modal = Some(Modal::Form(form));
    }

    fn save_form(&mut self) {
        let Some(Modal::Form(form)) = &mut self.modal else {
            return;
        };
        if form.kind == crate::form::FormKind::NewSpace {
            return self.submit_new_space();
        }
        if let Err(e) = form.normalize_key(&self.keys) {
            form.error = Some(e);
            return;
        }
        let mut file = self.file.clone();
        let host = match form.build_host(&mut file, &self.ids) {
            Ok(h) => h,
            Err(e) => {
                form.error = Some(e);
                return;
            }
        };
        let id = match &form.mode {
            FormMode::Edit(id) => id.clone(),
            _ => file.new_host_id(&host.name),
        };
        let name = host.name.clone();
        file.hosts.insert(id.clone(), host);
        if let Err(e) = file.save(&self.paths.hosts_file()) {
            form.error = Some(format!("Failed to save: {e:#}"));
            return;
        }
        self.file = file;
        self.modal = None;
        // Hapus filter agar host yang baru disimpan pasti terlihat.
        self.search.clear();
        self.list.set_query("");
        self.reload_entries(Some(Source::Shelm(id)));
        self.flash(format!("Host \"{name}\" saved"), false);
    }

    fn confirm_delete(&mut self) {
        let Some(entry) = self.list.selected_entry() else {
            return;
        };
        self.modal = Some(Modal::Confirm {
            message: format!("Delete host \"{}\"?", entry.host.name),
            action: ConfirmAction::Delete(entry.source.id().to_string()),
        });
    }

    fn delete_host(&mut self, id: &str) {
        let mut file = self.file.clone();
        let Some(host) = file.hosts.remove(id) else {
            return;
        };
        match file.save(&self.paths.hosts_file()) {
            Ok(()) => {
                self.file = file;
                // Hapus password tersimpan bila vault terbuka.
                let secret = format!("host/{id}/password");
                if self.vault.is_unlocked() {
                    let _ = self.vault.remove(&secret);
                }
                self.forget_specs(id);
                self.reload_entries(None);
                self.flash(format!("Host \"{}\" deleted", host.name), false);
            }
            Err(e) => self.flash(format!("Failed to save: {e:#}"), true),
        }
    }

    /// Navigasi grid kartu, `times` langkah.
    fn grid_nav(&mut self, dir: crate::host_grid::Nav, times: usize) {
        let lens: Vec<usize> = self.list.sections().iter().map(|(_, v)| v.len()).collect();
        let cols = self.host_grid.borrow().cols.max(1);
        let mut sel = self.list.selected_index();
        for _ in 0..times {
            sel = crate::host_grid::navigate(&lens, cols, sel, dir);
        }
        self.list.select_index(sel);
    }

    /// Baris kartu per layar (PgUp/PgDn).
    fn grid_page(&self) -> usize {
        (self.host_grid.borrow().viewport / crate::host_grid::CARD_H).max(1) as usize
    }

    /// Mouse di layar host: klik kartu memilih, klik ganda connect, klik chip
    /// mengganti filter, klik kanan membuka menu, roda menggeser baris. `true` bila perlu gambar ulang.
    fn host_mouse(&mut self, m: &crossterm::event::MouseEvent) -> bool {
        use crate::host_grid::Nav;
        match m.kind {
            MouseEventKind::ScrollUp => self.grid_nav(Nav::Up, 1),
            MouseEventKind::ScrollDown => self.grid_nav(Nav::Down, 1),
            MouseEventKind::Down(MouseButton::Left) => {
                let (card, chip) = {
                    let g = self.host_grid.borrow();
                    (g.card_at(m.column, m.row), g.chip_at(m.column, m.row))
                };
                if let Some(i) = chip {
                    if let Some(c) = self.list.chips().get(i) {
                        let f = c.filter.clone();
                        self.list.set_filter(f);
                    }
                } else if let Some(i) = card {
                    let now = Instant::now();
                    let double = self.host_click.is_some_and(|(t, j)| {
                        j == i && now.duration_since(t) < std::time::Duration::from_millis(400)
                    });
                    self.list.select_index(i);
                    if double {
                        self.host_click = None;
                        self.connect_selected();
                    } else {
                        self.host_click = Some((now, i));
                    }
                } else {
                    return false;
                }
            }
            MouseEventKind::Down(MouseButton::Right) => {
                let card = self.host_grid.borrow().card_at(m.column, m.row);
                let Some(i) = card else { return false };
                self.list.select_index(i);
                self.open_host_menu((m.column, m.row));
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod split_enter_tests {
    use super::*;

    #[test]
    fn shift_or_alt_enter_splits() {
        let ev = |m| KeyEvent::new(KeyCode::Enter, m);
        assert!(!split_enter(&ev(KeyModifiers::NONE)));
        assert!(split_enter(&ev(KeyModifiers::SHIFT)));
        assert!(split_enter(&ev(KeyModifiers::ALT)));
        assert!(!split_enter(&KeyEvent::new(
            KeyCode::Char('v'),
            KeyModifiers::SHIFT
        )));
    }
}
