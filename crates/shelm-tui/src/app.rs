//! State dan logika aplikasi: daftar host, tab sesi, modal, prompt koneksi.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, MouseEventKind};
use futures::StreamExt;
use ratatui::DefaultTerminal;
use ratatui::layout::Rect;
use shelm_core::ssh_config::{self, SshConfigHost};
use shelm_core::{HostTarget, HostsFile, IdentitiesFile, Paths, Vault, expand_tilde};
use shelm_ssh::{Connection, Prompt, PromptReply, PromptRequest, Prompter, ShellChannel};
use shelm_term::input::{self, MouseAction};
use shelm_term::{AlacrittyBackend, TermEvent};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until};

use crate::form::{Form, FormAction, FormMode};
use crate::hostlist::{HostList, Source, build_entries};
use crate::manage::{ManageKind, Manager};
use crate::prefix::{KeyOutcome, Prefix};
use crate::session::{AppEvent, Connected, SessionHandle, TabId, spawn_session};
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

pub enum TabState {
    Connecting,
    Live {
        session: SessionHandle,
        conn: Arc<Connection>,
    },
    Ended(String),
}

pub struct Tab {
    pub id: TabId,
    pub name: String,
    pub source: Source,
    pub target: HostTarget,
    pub state: TabState,
    /// Ada output baru saat tab tidak aktif.
    pub activity: bool,
    pub title: Option<String>,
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

pub enum Modal {
    Form(Form),
    Manager(Manager),
    Confirm {
        message: String,
        action: ConfirmAction,
    },
    Help,
    Vault(VaultModal),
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
    ssh_hosts: Vec<SshConfigHost>,
    pub(crate) list: HostList,
    pub(crate) searching: bool,
    pub(crate) search: LineInput,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) view: View,
    next_id: TabId,
    pub(crate) prompts: VecDeque<ActivePrompt>,
    pub(crate) modal: Option<Modal>,
    pub(crate) prefix: Prefix,
    pub(crate) flash: Option<Flash>,
    pub(crate) vault: Vault,
    /// Rahasia yang dicentang "simpan", menunggu login tab berhasil.
    pub(crate) pending_saves: HashMap<TabId, Vec<PendingSecret>>,
    pub(crate) tx: mpsc::Sender<AppEvent>,
    rx: mpsc::Receiver<AppEvent>,
    prompt_rx: mpsc::Receiver<PromptRequest>,
    prompter: Prompter,
    pub(crate) screen: (u16, u16),
    next_frame: Option<Instant>,
    last_draw: Instant,
    quit: bool,
}

/// Area pane terminal: baris 0 = tab bar, baris terakhir = status.
pub fn pane_area(cols: u16, rows: u16) -> Rect {
    Rect::new(0, 1, cols, rows.saturating_sub(2).max(1))
}

impl App {
    pub fn new(paths: Paths, screen: (u16, u16)) -> Result<Self> {
        let file = HostsFile::load(&paths.hosts_file())?;
        let vault = Vault::open(&paths.vault_file())?;
        let ids = IdentitiesFile::load(&paths.identities_file())?;
        let (git_remotes, ssh_hosts): (Vec<_>, Vec<_>) =
            ssh_config::load(&expand_tilde("~/.ssh/config"))
                .into_iter()
                .partition(|h| h.is_git_remote());
        let (tx, rx) = mpsc::channel(256);
        let (prompt_tx, prompt_rx) = mpsc::channel(16);
        let mut app = Self {
            paths,
            file,
            ids,
            ssh_hosts,
            list: HostList::default(),
            searching: false,
            search: LineInput::default(),
            tabs: Vec::new(),
            view: View::Hosts,
            next_id: 1,
            prompts: VecDeque::new(),
            modal: None,
            prefix: Prefix::default(),
            flash: None,
            vault,
            pending_saves: HashMap::new(),
            tx,
            rx,
            prompt_rx,
            prompter: Prompter::new(prompt_tx),
            screen,
            next_frame: Some(Instant::now()),
            last_draw: Instant::now(),
            quit: false,
        };
        app.list.hidden_git = git_remotes.len();
        app.reload_entries(None);
        Ok(app)
    }

    pub(crate) fn reload_entries(&mut self, keep: Option<Source>) {
        let entries = build_entries(&self.file, &self.ids, &self.ssh_hosts);
        self.list.set_entries(entries, keep);
    }

    pub(crate) fn pane(&self) -> Rect {
        pane_area(self.screen.0, self.screen.1)
    }

    fn schedule(&mut self) {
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

    pub async fn run(mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        let mut input = EventStream::new();
        let mut lock_tick = tokio::time::interval(Duration::from_secs(30));
        while !self.quit {
            let frame_at = self.next_frame;
            let flash_at = self.flash.as_ref().map(|f| f.until);
            tokio::select! {
                ev = input.next() => match ev {
                    Some(Ok(ev)) => self.on_event(ev),
                    Some(Err(e)) => return Err(e.into()),
                    None => break,
                },
                Some(ev) = self.rx.recv() => self.on_app_event(ev),
                Some(req) = self.prompt_rx.recv() => {
                    self.on_prompt_request(req);
                    self.schedule();
                }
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
                    if let View::Tab(i) = self.view
                        && let Some(TabState::Live { session, .. }) = self.tabs.get(i).map(|t| &t.state) {
                            session.clear_dirty();
                        }
                    terminal.draw(|f| self.draw(f))?;
                    self.last_draw = Instant::now();
                }
            }
        }
        self.shutdown().await;
        Ok(())
    }

    async fn shutdown(&mut self) {
        for tab in self.tabs.drain(..) {
            if let TabState::Live { conn, .. } = tab.state {
                let _ =
                    tokio::time::timeout(Duration::from_millis(300), shelm_ssh::disconnect(&conn))
                        .await;
            }
        }
    }

    fn tab_index(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn is_active(&self, idx: usize) -> bool {
        self.view == View::Tab(idx)
    }

    fn on_app_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::Dirty(id) => {
                let Some(i) = self.tab_index(id) else { return };
                if self.is_active(i) {
                    self.schedule();
                } else if !self.tabs[i].activity {
                    self.tabs[i].activity = true;
                    self.schedule();
                }
            }
            AppEvent::Term(id, ev) => {
                if let Some(i) = self.tab_index(id) {
                    match ev {
                        TermEvent::Title(t) => self.tabs[i].title = Some(t),
                        TermEvent::ResetTitle => self.tabs[i].title = None,
                        TermEvent::Bell => {}
                    }
                    self.schedule();
                }
            }
            AppEvent::Closed(id, status) => {
                if let Some(i) = self.tab_index(id) {
                    let msg = match status {
                        Some(code) => format!("Sesi selesai (exit {code})"),
                        None => "Koneksi ditutup oleh server".to_string(),
                    };
                    let old = std::mem::replace(&mut self.tabs[i].state, TabState::Ended(msg));
                    disconnect_in_background(old);
                    self.schedule();
                }
            }
            AppEvent::Connected(id, c) => {
                let Connected { session, conn } = *c;
                match self.tab_index(id) {
                    Some(i) => {
                        let pane = self.pane();
                        session.resize(pane.width, pane.height);
                        self.tabs[i].state = TabState::Live {
                            session,
                            conn: Arc::new(conn),
                        };
                        self.save_pending_for(id);
                        self.schedule();
                    }
                    // Tab sudah ditutup selama proses koneksi.
                    None => {
                        self.discard_pending_for(id);
                        tokio::spawn(async move { shelm_ssh::disconnect(&conn).await });
                    }
                }
            }
            AppEvent::VaultKey(purpose, result) => {
                self.on_vault_key(purpose, result);
                self.schedule();
            }
            AppEvent::ConnectFailed(id, err) => {
                self.discard_pending_for(id);
                if let Some(i) = self.tab_index(id) {
                    self.tabs[i].state = TabState::Ended(format!("Gagal terhubung: {err}"));
                    self.schedule();
                }
            }
        }
    }

    fn live_session(&self) -> Option<&SessionHandle> {
        match self.view {
            View::Tab(i) => match &self.tabs.get(i)?.state {
                TabState::Live { session, .. } => Some(session),
                _ => None,
            },
            View::Hosts => None,
        }
    }

    /// Terminal menerima input langsung hanya bila tidak ada overlay.
    fn terminal_has_focus(&self) -> bool {
        self.prompts.is_empty() && self.modal.is_none()
    }

    fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => self.on_key(k),
            Event::Key(_) => return,
            Event::Paste(text) => self.on_paste(&text),
            Event::Mouse(m) => {
                if !self.terminal_has_focus() {
                    return;
                }
                if let Some(s) = self.live_session() {
                    let a = self.pane();
                    match input::encode_mouse(
                        &m,
                        (a.x, a.y, a.width, a.height),
                        &s.backend.input_mode(),
                    ) {
                        MouseAction::Send(b) => s.send_input(b),
                        MouseAction::Scroll(d) => s.backend.scroll(d),
                        MouseAction::None => return,
                    }
                } else if self.view == View::Hosts {
                    match m.kind {
                        MouseEventKind::ScrollUp => self.list.move_by(-1),
                        MouseEventKind::ScrollDown => self.list.move_by(1),
                        _ => return,
                    }
                } else {
                    return;
                }
            }
            Event::FocusGained | Event::FocusLost => {
                let gained = matches!(ev, Event::FocusGained);
                if let Some(s) = self.live_session()
                    && let Some(b) = input::encode_focus(gained, &s.backend.input_mode())
                {
                    s.send_input(b);
                }
                return;
            }
            Event::Resize(w, h) => {
                self.screen = (w, h);
                let pane = self.pane();
                for t in &self.tabs {
                    if let TabState::Live { session, .. } = &t.state {
                        session.resize(pane.width, pane.height);
                    }
                }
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
        } else if let Some(Modal::Form(f)) = &mut self.modal {
            let focus = f.focus;
            insert(&mut f.fields[focus]);
        } else if let Some(Modal::Manager(Manager { form: Some(f), .. })) = &mut self.modal {
            let focus = f.focus;
            insert(&mut f.fields[focus]);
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
        } else if let Some(s) = self.live_session() {
            s.backend.scroll(0);
            s.send_input(input::encode_paste(text, &s.backend.input_mode()));
        }
    }

    fn on_key(&mut self, k: KeyEvent) {
        if !self.prompts.is_empty() {
            self.prompt_key(k);
        } else if self.modal.is_some() {
            self.modal_key(k);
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
                KeyCode::Char('n') | KeyCode::Esc => self.modal = None,
                _ => {}
            },
            Some(Modal::Help) => self.modal = None,
            Some(Modal::Vault(_)) => self.vault_modal_key(k),
            Some(Modal::Manager(_)) => self.manager_key(k),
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
                    self.connect_selected();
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
        match k.code {
            KeyCode::Char('j') | KeyCode::Down => self.list.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.list.move_by(-1),
            KeyCode::PageDown => self.list.move_by(10),
            KeyCode::PageUp => self.list.move_by(-10),
            KeyCode::Char('g') | KeyCode::Home => self.list.select_first(),
            KeyCode::Char('G') | KeyCode::End => self.list.select_last(),
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Enter => self.connect_selected(),
            KeyCode::Char('n') => {
                let form = Form::host(&Default::default(), &self.file, &self.ids, FormMode::New);
                self.modal = Some(Modal::Form(form));
            }
            KeyCode::Char('i') => self.open_manager(ManageKind::Identities),
            KeyCode::Char('m') => self.open_manager(ManageKind::Groups),
            KeyCode::Char('e') => self.edit_selected(),
            KeyCode::Char('d') | KeyCode::Delete => self.confirm_delete(),
            KeyCode::Tab if !self.tabs.is_empty() => self.view = View::Tab(0),
            KeyCode::Char(c @ '1'..='9') => self.goto_tab(c as usize - '0' as usize),
            KeyCode::Char('?') => self.modal = Some(Modal::Help),
            KeyCode::Char('L') => self.toggle_vault(),
            KeyCode::Char('q') => self.request_quit(),
            KeyCode::Esc if !self.list.query().is_empty() => {
                self.search.clear();
                self.list.set_query("");
            }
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
            KeyOutcome::CloseTab => {
                if let View::Tab(i) = self.view {
                    self.close_tab(i);
                }
            }
            KeyOutcome::ScrollPageUp | KeyOutcome::ScrollPageDown => {
                if let Some(s) = self.live_session() {
                    let page = (self.pane().height as i32 - 1).max(1);
                    let d = if outcome == KeyOutcome::ScrollPageUp {
                        page
                    } else {
                        -page
                    };
                    s.backend.scroll(d);
                }
            }
            KeyOutcome::SendBytes(b) => {
                if let Some(s) = self.live_session() {
                    s.backend.scroll(0);
                    s.send_input(b);
                }
            }
            KeyOutcome::Forward(_) | KeyOutcome::Consumed => {}
        }
    }

    fn tab_key(&mut self, i: usize, k: KeyEvent) {
        let k = match self.prefix.on_key(k) {
            KeyOutcome::Forward(k) => k,
            other => {
                self.global_prefix(other);
                return;
            }
        };
        let Some(tab) = self.tabs.get(i) else { return };
        match &tab.state {
            TabState::Live { session, .. } => {
                if let Some(bytes) = input::encode_key(&k, &session.backend.input_mode()) {
                    session.backend.scroll(0);
                    session.send_input(bytes);
                }
            }
            TabState::Connecting => {
                if k.code == KeyCode::Esc {
                    self.close_tab(i);
                }
            }
            TabState::Ended(_) => match k.code {
                KeyCode::Char('r') => self.reconnect(i),
                KeyCode::Char('x') | KeyCode::Enter => self.close_tab(i),
                KeyCode::Esc => self.view = View::Hosts,
                _ => {}
            },
        }
    }

    fn goto_tab(&mut self, n: usize) {
        if (1..=self.tabs.len()).contains(&n) {
            self.view = View::Tab(n - 1);
            self.tabs[n - 1].activity = false;
        }
    }

    /// Putar antar [Hosts, tab1, tab2, ...].
    fn cycle(&mut self, delta: i32) {
        let len = self.tabs.len() as i32 + 1;
        let cur = match self.view {
            View::Hosts => 0,
            View::Tab(i) => i as i32 + 1,
        };
        let next = (cur + delta).rem_euclid(len);
        if next == 0 {
            self.view = View::Hosts;
        } else {
            self.goto_tab(next as usize);
        }
    }

    fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(i);
        disconnect_in_background(tab.state);
        self.view = if self.tabs.is_empty() {
            View::Hosts
        } else {
            View::Tab(i.min(self.tabs.len() - 1))
        };
    }

    fn request_quit(&mut self) {
        let open = self
            .tabs
            .iter()
            .filter(|t| !matches!(t.state, TabState::Ended(_)))
            .count();
        if open == 0 {
            self.quit = true;
        } else {
            self.modal = Some(Modal::Confirm {
                message: format!("Tutup {open} sesi aktif dan keluar dari shelm?"),
                action: ConfirmAction::Quit,
            });
        }
    }

    fn connect_selected(&mut self) {
        let Some(entry) = self.list.selected_entry().cloned() else {
            return;
        };
        if let Some(e) = &entry.error {
            self.flash(format!("Tidak bisa connect: {e}"), true);
            return;
        }
        if let Some(w) = &entry.warning {
            self.flash(w.clone(), false);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab {
            id,
            name: entry.host.name.clone(),
            source: entry.source.clone(),
            target: entry.target.clone(),
            state: TabState::Connecting,
            activity: false,
            title: None,
        });
        self.view = View::Tab(self.tabs.len() - 1);
        self.start_connect(id, entry.target);
    }

    fn reconnect(&mut self, i: usize) {
        let tab = &mut self.tabs[i];
        tab.state = TabState::Connecting;
        tab.title = None;
        let (id, target) = (tab.id, tab.target.clone());
        self.start_connect(id, target);
    }

    fn start_connect(&self, id: TabId, target: HostTarget) {
        let tx = self.tx.clone();
        let prompter = self.prompter.with_context(id);
        let known_hosts = self.paths.known_hosts();
        let pane = self.pane();
        tokio::spawn(async move {
            let opened = async {
                let conn = shelm_ssh::connect(&target, known_hosts, prompter).await?;
                let shell = ShellChannel::open(&conn, pane.width, pane.height).await?;
                anyhow::Ok((conn, shell))
            }
            .await;
            let ev = match opened {
                Ok((conn, shell)) => {
                    let (backend, (replies, events)) =
                        AlacrittyBackend::new(pane.width, pane.height);
                    let session =
                        spawn_session(id, Arc::new(backend), shell, replies, events, tx.clone());
                    if let Some(cmd) = &target.startup {
                        session.send_input(format!("{cmd}\r").into_bytes());
                    }
                    AppEvent::Connected(id, Box::new(Connected { session, conn }))
                }
                Err(e) => AppEvent::ConnectFailed(id, format!("{e:#}")),
            };
            let _ = tx.send(ev).await;
        });
    }

    fn edit_selected(&mut self) {
        let Some(entry) = self.list.selected_entry() else {
            return;
        };
        let mode = match &entry.source {
            Source::Shelm(id) => FormMode::Edit(id.clone()),
            Source::SshConfig(alias) => FormMode::Import(alias.clone()),
        };
        let form = Form::host(&entry.host, &self.file, &self.ids, mode);
        self.modal = Some(Modal::Form(form));
    }

    fn save_form(&mut self) {
        let Some(Modal::Form(form)) = &mut self.modal else {
            return;
        };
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
            form.error = Some(format!("Gagal menyimpan: {e:#}"));
            return;
        }
        self.file = file;
        self.modal = None;
        // Hapus filter agar host yang baru disimpan pasti terlihat.
        self.search.clear();
        self.list.set_query("");
        self.reload_entries(Some(Source::Shelm(id)));
        self.flash(format!("Host \"{name}\" tersimpan"), false);
    }

    fn confirm_delete(&mut self) {
        let Some(entry) = self.list.selected_entry() else {
            return;
        };
        match &entry.source {
            Source::Shelm(id) => {
                self.modal = Some(Modal::Confirm {
                    message: format!("Hapus host \"{}\"?", entry.host.name),
                    action: ConfirmAction::Delete(id.clone()),
                })
            }
            Source::SshConfig(_) => self.flash(
                "Host dari ~/.ssh/config hanya-baca. Tekan e untuk mengimpor ke shelm.",
                true,
            ),
        }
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
                self.reload_entries(None);
                self.flash(format!("Host \"{}\" dihapus", host.name), false);
            }
            Err(e) => self.flash(format!("Gagal menyimpan: {e:#}"), true),
        }
    }
}

fn disconnect_in_background(state: TabState) {
    if let TabState::Live { conn, .. } = state {
        tokio::spawn(async move { shelm_ssh::disconnect(&conn).await });
    }
}
