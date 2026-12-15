//! Panel port forwarding: rule tersimpan di forwards.toml, start/stop,
//! status koneksi. Forward memakai koneksi pane yang sudah ada ke host yang
//! sama, atau membuka koneksi background tanpa terminal.

use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use shelm_core::forwards::parse_addr;
use shelm_core::{Forward, ForwardKind};
use shelm_ssh::Connection;
use shelm_ssh::forward::{self, Running, Spec};

use crate::app::{App, Modal};
use crate::form::{Form, FormAction, FormMode};
use crate::hostlist::{Entry, Source};
use crate::layout::PaneId;
use crate::session::AppEvent;

pub enum FwdRuntime {
    Starting,
    Running(Box<Running>, Source),
    Failed(String),
}

pub struct FwdPanel {
    pub selected: usize,
    pub form: Option<Form>,
    pub confirm: Option<String>,
    pub error: Option<String>,
    /// Host terpilih saat panel dibuka (isi awal rule baru).
    pub default_host: Option<String>,
}

pub struct FwdResult {
    pub ctx: PaneId,
    pub result: Result<Box<Running>, String>,
    pub source: Source,
}

fn spec_of(f: &Forward) -> Result<Spec, String> {
    let bind = parse_addr(&f.bind)?;
    let target = || parse_addr(f.target.as_deref().unwrap_or(""));
    Ok(match f.kind {
        ForwardKind::Local => Spec::Local {
            bind,
            target: target()?,
        },
        ForwardKind::Remote => Spec::Remote {
            bind,
            target: target()?,
        },
        ForwardKind::Dynamic => Spec::Dynamic { bind },
    })
}

fn source_key(src: &Source) -> &str {
    match src {
        Source::Shelm(id) => id,
        Source::SshConfig(alias) => alias,
    }
}

/// Lepas koneksi; putuskan bila tidak dipakai pane/forward lain.
fn release_conn(conn: Arc<Connection>) {
    if Arc::strong_count(&conn) == 1 {
        tokio::spawn(async move { shelm_ssh::disconnect(&conn).await });
    }
}

impl App {
    /// Ids rule, urut nama.
    pub(crate) fn forward_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.forwards.forwards.keys().cloned().collect();
        ids.sort_by_key(|id| self.forwards.forwards[id].name.to_lowercase());
        ids
    }

    pub(crate) fn running_forwards(&self) -> usize {
        self.fwd_rt
            .values()
            .filter(|r| matches!(r, FwdRuntime::Running(..)))
            .count()
    }

    /// Entri host untuk kunci di forwards.toml (id host shelm diutamakan).
    fn forward_entry(&self, key: &str) -> Option<&Entry> {
        let es = &self.list.entries;
        es.iter()
            .find(|e| matches!(&e.source, Source::Shelm(id) if id == key))
            .or_else(|| {
                es.iter()
                    .find(|e| matches!(&e.source, Source::SshConfig(a) if a == key))
            })
    }

    pub(crate) fn forward_host_name(&self, key: &str) -> String {
        self.forward_entry(key)
            .map(|e| e.host.name.clone())
            .unwrap_or_else(|| key.to_string())
    }

    /// Cari host dari nama/id/alias yang diketik user.
    fn find_host_key(&self, name: &str) -> Option<String> {
        let n = name.trim();
        self.list
            .entries
            .iter()
            .find(|e| {
                e.host.name.eq_ignore_ascii_case(n) || source_key(&e.source).eq_ignore_ascii_case(n)
            })
            .map(|e| source_key(&e.source).to_string())
    }

    pub(crate) fn open_forwards(&mut self) {
        let default_host = match self.view {
            crate::app::View::Hosts => self.list.selected_entry().map(|e| e.host.name.clone()),
            crate::app::View::Tab(_) => self
                .active_tab()
                .and_then(|t| t.focused())
                .map(|p| p.name.clone()),
        };
        self.modal = Some(Modal::Forwards(FwdPanel {
            selected: 0,
            form: None,
            confirm: None,
            error: None,
            default_host,
        }));
    }

    /// Koneksi hidup yang bisa dipakai bersama untuk host ini.
    fn shared_conn(&self, src: &Source) -> Option<Arc<Connection>> {
        let from_panes = self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|p| &p.source == src)
            .find_map(|p| p.state.conn().filter(|c| !c.is_closed()).cloned());
        from_panes.or_else(|| {
            self.fwd_rt.values().find_map(|r| match r {
                FwdRuntime::Running(run, s) if s == src && !run.connection().is_closed() => {
                    Some(run.connection().clone())
                }
                _ => None,
            })
        })
    }

    pub(crate) fn start_forward(&mut self, fid: &str) {
        let Some(f) = self.forwards.forwards.get(fid).cloned() else {
            return;
        };
        if matches!(
            self.fwd_rt.get(fid),
            Some(FwdRuntime::Running(..) | FwdRuntime::Starting)
        ) {
            return;
        }
        let spec = match spec_of(&f) {
            Ok(s) => s,
            Err(e) => {
                self.fwd_rt.insert(fid.to_string(), FwdRuntime::Failed(e));
                return;
            }
        };
        let Some(entry) = self.forward_entry(&f.host).cloned() else {
            self.fwd_rt.insert(
                fid.to_string(),
                FwdRuntime::Failed(format!("host \"{}\" tidak ditemukan", f.host)),
            );
            return;
        };
        if let Some(e) = &entry.error {
            self.fwd_rt
                .insert(fid.to_string(), FwdRuntime::Failed(e.clone()));
            return;
        }
        let shared = self.shared_conn(&entry.source);
        let ctx = self.next_id;
        self.next_id += 1;
        let prompter = self.prompter.with_context(ctx);
        let known_hosts = self.paths.known_hosts();
        let tx = self.tx.clone();
        let fid_owned = fid.to_string();
        self.fwd_rt.insert(fid_owned.clone(), FwdRuntime::Starting);
        tokio::spawn(async move {
            let result = async {
                let conn = match shared {
                    Some(c) => c,
                    None => {
                        Arc::new(shelm_ssh::connect(&entry.target, known_hosts, prompter).await?)
                    }
                };
                forward::start(conn, spec).await
            }
            .await
            .map(Box::new)
            .map_err(|e| format!("{e:#}"));
            let ev = FwdResult {
                ctx,
                result,
                source: entry.source,
            };
            let _ = tx.send(AppEvent::Forward(fid_owned, Box::new(ev))).await;
        });
    }

    pub(crate) fn stop_forward(&mut self, fid: &str) {
        if let Some(FwdRuntime::Running(run, _)) = self.fwd_rt.remove(fid) {
            tokio::spawn(async move {
                let conn = run.stop().await;
                release_conn(conn);
            });
        }
    }

    pub(crate) fn on_forward_result(&mut self, fid: String, res: FwdResult) {
        // Rule dihentikan/dihapus sementara koneksi berjalan.
        if !matches!(self.fwd_rt.get(&fid), Some(FwdRuntime::Starting)) {
            if let Ok(run) = res.result {
                tokio::spawn(async move { release_conn(run.stop().await) });
            }
            return;
        }
        let name = self
            .forwards
            .forwards
            .get(&fid)
            .map(|f| f.name.clone())
            .unwrap_or_default();
        match res.result {
            Ok(run) => {
                self.flash(
                    format!("Forward \"{name}\" aktif di port {}", run.bound_port),
                    false,
                );
                self.fwd_rt
                    .insert(fid, FwdRuntime::Running(run, res.source));
                self.save_pending_for(res.ctx);
            }
            Err(e) => {
                self.discard_pending_for(res.ctx);
                self.flash(format!("Forward \"{name}\" gagal: {e}"), true);
                self.fwd_rt.insert(fid, FwdRuntime::Failed(e));
            }
        }
    }

    /// Tandai forward yang koneksi SSH-nya sudah putus.
    pub(crate) fn check_forwards(&mut self) -> bool {
        let dead: Vec<String> = self
            .fwd_rt
            .iter()
            .filter(
                |(_, r)| matches!(r, FwdRuntime::Running(run, _) if run.connection().is_closed()),
            )
            .map(|(k, _)| k.clone())
            .collect();
        for k in &dead {
            self.fwd_rt
                .insert(k.clone(), FwdRuntime::Failed("koneksi SSH terputus".into()));
        }
        !dead.is_empty()
    }

    pub(crate) fn autostart_forwards(&mut self) {
        let ids: Vec<String> = self
            .forward_ids()
            .into_iter()
            .filter(|id| self.forwards.forwards[id].auto_start)
            .collect();
        for id in ids {
            self.start_forward(&id);
        }
    }

    pub(crate) fn forwards_key(&mut self, k: KeyEvent) {
        let ids = self.forward_ids();
        let Some(Modal::Forwards(p)) = &mut self.modal else {
            return;
        };
        if let Some(form) = &mut p.form {
            match form.handle_key(&k) {
                FormAction::Submit => self.save_forward_form(),
                FormAction::Cancel => p.form = None,
                FormAction::None => {}
            }
            return;
        }
        if let Some(fid) = p.confirm.take() {
            if matches!(k.code, KeyCode::Char('y') | KeyCode::Enter) {
                self.delete_forward(&fid);
            }
            return;
        }
        p.error = None;
        let len = ids.len();
        let sel = ids.get(p.selected).cloned();
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
            KeyCode::Char('j') | KeyCode::Down if len > 0 => {
                p.selected = (p.selected + 1).min(len - 1)
            }
            KeyCode::Char('k') | KeyCode::Up => p.selected = p.selected.saturating_sub(1),
            KeyCode::Char('n') => {
                let host = p.default_host.clone().unwrap_or_default();
                let f = Forward {
                    bind: String::new(),
                    ..Default::default()
                };
                p.form = Some(Form::forward(&f, &host, FormMode::New));
            }
            KeyCode::Char('e') => {
                if let Some(fid) = sel {
                    let f = self.forwards.forwards[&fid].clone();
                    let host = self.forward_host_name(&f.host);
                    if let Some(Modal::Forwards(p)) = &mut self.modal {
                        p.form = Some(Form::forward(&f, &host, FormMode::Edit(fid)));
                    }
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => p.confirm = sel,
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(fid) = sel {
                    match self.fwd_rt.get(&fid) {
                        Some(FwdRuntime::Running(..)) => self.stop_forward(&fid),
                        Some(FwdRuntime::Starting) => {
                            self.fwd_rt.remove(&fid);
                        }
                        _ => self.start_forward(&fid),
                    }
                }
            }
            KeyCode::Char('a') => {
                if let Some(fid) = sel {
                    let mut file = self.forwards.clone();
                    if let Some(f) = file.forwards.get_mut(&fid) {
                        f.auto_start = !f.auto_start;
                    }
                    match file.save(&self.paths.forwards_file()) {
                        Ok(()) => self.forwards = file,
                        Err(e) => self.flash(format!("Gagal menyimpan: {e:#}"), true),
                    }
                }
            }
            _ => {}
        }
    }

    fn save_forward_form(&mut self) {
        let built = {
            let Some(Modal::Forwards(p)) = &self.modal else {
                return;
            };
            let Some(form) = &p.form else { return };
            form.build_forward(|n| self.find_host_key(n))
                .map(|f| (f, form.mode.clone()))
        };
        let Some(Modal::Forwards(p)) = &mut self.modal else {
            return;
        };
        let (fwd, mode) = match built {
            Ok(x) => x,
            Err(e) => {
                if let Some(form) = &mut p.form {
                    form.error = Some(e);
                }
                return;
            }
        };
        let mut file = self.forwards.clone();
        let fid = match &mode {
            FormMode::Edit(id) => id.clone(),
            _ => file.new_id(&fwd.name),
        };
        file.forwards.insert(fid.clone(), fwd);
        if let Err(e) = file.save(&self.paths.forwards_file()) {
            if let Some(form) = &mut p.form {
                form.error = Some(format!("Gagal menyimpan: {e:#}"));
            }
            return;
        }
        p.form = None;
        self.forwards = file;
        if let Some(pos) = self.forward_ids().iter().position(|i| i == &fid)
            && let Some(Modal::Forwards(p)) = &mut self.modal
        {
            p.selected = pos;
        }
        let restart = matches!(self.fwd_rt.get(&fid), Some(FwdRuntime::Running(..)));
        if restart {
            self.stop_forward(&fid);
            self.start_forward(&fid);
        }
        self.flash("Rule tersimpan", false);
    }

    fn delete_forward(&mut self, fid: &str) {
        self.stop_forward(fid);
        self.fwd_rt.remove(fid);
        let mut file = self.forwards.clone();
        file.forwards.remove(fid);
        match file.save(&self.paths.forwards_file()) {
            Ok(()) => {
                self.forwards = file;
                let len = self.forwards.forwards.len();
                if let Some(Modal::Forwards(p)) = &mut self.modal {
                    p.selected = p.selected.min(len.saturating_sub(1));
                }
                self.flash("Rule dihapus", false);
            }
            Err(e) => self.flash(format!("Gagal menyimpan: {e:#}"), true),
        }
    }

    pub(crate) fn shutdown_forwards(&mut self) -> Vec<Arc<Connection>> {
        let mut conns = Vec::new();
        for (_, r) in self.fwd_rt.drain() {
            if let FwdRuntime::Running(run, _) = r {
                conns.push(run.connection().clone());
            }
        }
        conns
    }
}
