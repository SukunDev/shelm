//! Panel port forwarding: rule tersimpan di forwards.toml, start/stop,
//! status koneksi. Forward memakai koneksi pane yang sudah ada ke host yang
//! sama, atau membuka koneksi background tanpa terminal.

use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent};
use shelm_core::forwards::{parse_addr, parse_endpoint};
use shelm_core::{Forward, ForwardKind};
use shelm_ssh::forward::{self, Running, SocksAuth, Spec};
use shelm_ssh::{Connection, Prompt};
use tokio::time::Instant;

use crate::app::{App, Modal};
use crate::form::{Form, FormAction, FormMode};
use crate::hostlist::{Entry, Source};
use crate::layout::PaneId;
use crate::session::AppEvent;

pub enum FwdRuntime {
    /// Sedang connect. `retry` = nomor percobaan otomatis (sambung ulang).
    Starting {
        retry: Option<u32>,
    },
    Running(Box<Running>, Source),
    /// Koneksi SSH putus; menunggu percobaan berikutnya di background.
    Reconnecting {
        attempt: u32,
        retry_at: Instant,
        error: String,
    },
    Failed(String),
}

/// Kecepatan live satu forward, dicuplik tiap tick kesehatan (1 detik) dari
/// counter byte `ForwardStats`.
#[derive(Debug, Default, Clone)]
pub struct Rate {
    last: Option<(u64, u64, Instant)>,
    /// Byte per detik masuk (tujuan → klien) dan keluar.
    pub down: f64,
    pub up: f64,
}

impl Rate {
    /// Catat nilai counter saat ini. Counter yang mengecil berarti forward
    /// dimulai ulang dengan statistik baru dari 0.
    pub fn sample(&mut self, bytes_in: u64, bytes_out: u64, now: Instant) {
        if let Some((li, lo, at)) = self.last {
            let dt = now.saturating_duration_since(at).as_secs_f64();
            if dt > 0.0 {
                self.down = smooth(self.down, delta(li, bytes_in) as f64 / dt);
                self.up = smooth(self.up, delta(lo, bytes_out) as f64 / dt);
            }
        }
        self.last = Some((bytes_in, bytes_out, now));
    }

    /// Ada trafik yang layak ditampilkan.
    pub fn active(&self) -> bool {
        self.down > 0.0 || self.up > 0.0
    }
}

fn delta(last: u64, now: u64) -> u64 {
    if now >= last { now - last } else { now }
}

/// Penghalusan ringan antar-detik selama trafik berjalan. Detik tanpa
/// trafik langsung 0, agar transfer yang selesai tidak tampak masih jalan.
fn smooth(prev: f64, cur: f64) -> f64 {
    if cur == 0.0 || prev == 0.0 {
        cur
    } else {
        prev * 0.3 + cur * 0.7
    }
}

/// "1.2 MB/s".
pub fn human_rate(bps: f64) -> String {
    format!("{}/s", crate::sftp_ui::human_size(bps as u64))
}

/// Versi ringkas untuk kolom sempit: "512B/s", "40K/s", "2.4M/s".
pub fn short_rate(bps: f64) -> String {
    const U: [&str; 4] = ["B", "K", "M", "G"];
    let mut v = bps.max(0.0);
    let mut i = 0;
    // Ganti satuan mulai 1000 (bukan 1024) agar maksimal 3 digit: `999K/s`,
    // lalu `1.0M/s`; kolom status hanya ±23 karakter.
    while v >= 1000.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 || v >= 100.0 {
        format!("{v:.0}{}/s", U[i])
    } else {
        format!("{v:.1}{}/s", U[i])
    }
}

/// Jeda sebelum percobaan sambung ulang forward berikutnya, setelah `done`
/// percobaan: 2, 4, 8, 16, 32, lalu 60 detik (tanpa batas jumlah).
pub fn fwd_delay(done: u32) -> Duration {
    Duration::from_secs((2u64 << done.min(5)).min(60))
}

/// Pesan untuk forward yang tidak bisa disambung ulang tanpa input user.
const NEED_LOGIN: &str = "manual login required — press Enter to start";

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

/// Spec forward. Untuk D, autentikasi diisi belakangan (password dari vault).
fn spec_of(f: &Forward) -> Result<Spec, String> {
    let target = || parse_endpoint(f.target.as_deref().unwrap_or(""));
    Ok(match f.kind {
        ForwardKind::Local => Spec::Local {
            bind: parse_endpoint(&f.bind)?,
            target: target()?,
        },
        ForwardKind::Remote => Spec::Remote {
            bind: parse_endpoint(&f.bind)?,
            target: target()?,
        },
        ForwardKind::Dynamic => Spec::Dynamic {
            bind: parse_addr(&f.bind)?,
            auth: None,
        },
    })
}

fn source_key(src: &Source) -> &str {
    src.id()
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
        self.list.entries.iter().find(|e| e.source.id() == key)
    }

    pub(crate) fn forward_host_name(&self, key: &str) -> String {
        self.forward_entry(key)
            .map(|e| e.host.name.clone())
            .unwrap_or_else(|| key.to_string())
    }

    /// Cari host dari nama atau id yang diketik user.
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
    pub(crate) fn shared_conn(&self, src: &Source) -> Option<Arc<Connection>> {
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
        self.start_forward_with(fid, None);
    }

    /// Mulai rule `fid`. `retry` = nomor percobaan sambung ulang otomatis:
    /// prompt yang butuh input user tidak ditampilkan, rule menjadi
    /// "perlu login manual".
    fn start_forward_with(&mut self, fid: &str, retry: Option<u32>) {
        let Some(f) = self.forwards.forwards.get(fid).cloned() else {
            return;
        };
        if matches!(
            self.fwd_rt.get(fid),
            Some(FwdRuntime::Running(..) | FwdRuntime::Starting { .. })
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
                FwdRuntime::Failed(format!("host \"{}\" not found", f.host)),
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
        if retry.is_some() {
            self.silent_ctx.insert(ctx);
        }
        self.fwd_rt
            .insert(fid_owned.clone(), FwdRuntime::Starting { retry });
        let socks = f.socks_user().map(|u| {
            let label = format!("SOCKS password \"{}\"", f.name);
            (u.to_string(), label, Forward::socks_vault_key(fid))
        });
        tokio::spawn(async move {
            let result = async {
                let mut spec = spec;
                // Password SOCKS hanya dari vault (dibuka bila perlu).
                if let (Some((user, label, vault_key)), Spec::Dynamic { auth, .. }) =
                    (socks, &mut spec)
                {
                    let pass = prompter
                        .secret(Prompt::VaultSecret { label, vault_key })
                        .await?
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "SOCKS password not found in vault (edit the forward to set it)"
                            )
                        })?;
                    *auth = Some(SocksAuth {
                        user,
                        pass: zeroize::Zeroizing::new(pass),
                    });
                }
                let conn = match shared {
                    Some(c) => c,
                    None => {
                        let c = Arc::new(
                            shelm_ssh::connect(&entry.target, known_hosts, prompter).await?,
                        );
                        let up =
                            AppEvent::ConnUp(entry.source.id().to_string(), Arc::downgrade(&c));
                        let _ = tx.send(up).await;
                        c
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
        let result = res.result.as_ref().map(|_| ()).map_err(Clone::clone);
        self.on_forward_result_inner(&fid, res);
        self.release_queue(&fid, result);
    }

    fn on_forward_result_inner(&mut self, fid: &str, res: FwdResult) {
        let fid = fid.to_string();
        self.silent_ctx.remove(&res.ctx);
        let blocked = self.silent_blocked.remove(&res.ctx);
        // Rule dihentikan/dihapus sementara koneksi berjalan.
        let Some(FwdRuntime::Starting { retry }) = self.fwd_rt.get(&fid) else {
            if let Ok(run) = res.result {
                tokio::spawn(async move { release_conn(run.stop().await) });
            }
            return;
        };
        let retry = *retry;
        let name = self
            .forwards
            .forwards
            .get(&fid)
            .map(|f| f.name.clone())
            .unwrap_or_default();
        match res.result {
            Ok(run) => {
                let msg = match retry {
                    Some(_) => format!("Forward \"{name}\" reconnected"),
                    None => match &run.bound {
                        shelm_ssh::forward::Endpoint::Unix(path) => {
                            format!("Forward \"{name}\" running on {path}")
                        }
                        _ => format!("Forward \"{name}\" running on port {}", run.bound_port),
                    },
                };
                self.flash(msg, false);
                self.fwd_rt
                    .insert(fid, FwdRuntime::Running(run, res.source));
                self.save_pending_for(res.ctx);
            }
            Err(e) => {
                self.discard_pending_for(res.ctx);
                match retry {
                    // Sambung ulang butuh input user: berhenti, tunggu start manual.
                    Some(_) if blocked => {
                        self.flash(format!("Forward \"{name}\": {NEED_LOGIN}"), true);
                        self.fwd_rt
                            .insert(fid, FwdRuntime::Failed(NEED_LOGIN.into()));
                    }
                    Some(attempt) => {
                        let retry_at = Instant::now() + fwd_delay(attempt);
                        self.fwd_rt.insert(
                            fid,
                            FwdRuntime::Reconnecting {
                                attempt,
                                retry_at,
                                error: e,
                            },
                        );
                    }
                    None => {
                        self.flash(format!("Forward \"{name}\" failed: {e}"), true);
                        self.fwd_rt.insert(fid, FwdRuntime::Failed(e));
                    }
                }
            }
        }
    }

    /// Tick 1 detik: forward yang koneksi SSH-nya putus mulai menunggu sambung
    /// ulang, dan yang hitungan mundurnya habis dicoba lagi. `true` bila ada
    /// perubahan status.
    pub(crate) fn check_forwards(&mut self) -> bool {
        let now = Instant::now();
        self.sample_forward_rates(now);
        let dead: Vec<String> = self
            .fwd_rt
            .iter()
            .filter(
                |(_, r)| matches!(r, FwdRuntime::Running(run, _) if run.connection().is_closed()),
            )
            .map(|(k, _)| k.clone())
            .collect();
        for k in &dead {
            if let Some(FwdRuntime::Running(run, _)) = self.fwd_rt.remove(k) {
                // Lepas listener lokal agar port bisa dibuka lagi saat tersambung.
                tokio::spawn(async move { drop(run.stop().await) });
            }
            self.fwd_rt.insert(
                k.clone(),
                FwdRuntime::Reconnecting {
                    attempt: 0,
                    retry_at: now + fwd_delay(0),
                    error: "SSH connection lost".into(),
                },
            );
        }
        let due: Vec<(String, u32)> = self
            .fwd_rt
            .iter()
            .filter_map(|(k, r)| match r {
                FwdRuntime::Reconnecting {
                    attempt, retry_at, ..
                } if *retry_at <= now => Some((k.clone(), *attempt)),
                _ => None,
            })
            .collect();
        // Satu percobaan per host pada satu waktu: forward lain ke host yang
        // sama menunggu, lalu memakai koneksi barunya (`shared_conn`).
        let hosts: std::collections::HashMap<String, String> = self
            .forwards
            .forwards
            .iter()
            .map(|(id, f)| (id.clone(), f.host.clone()))
            .collect();
        let mut busy: std::collections::HashSet<&str> = self
            .fwd_rt
            .iter()
            .filter(|(_, r)| matches!(r, FwdRuntime::Starting { retry: Some(_) }))
            .filter_map(|(k, _)| hosts.get(k).map(String::as_str))
            .collect();
        let mut started = false;
        for (k, attempt) in &due {
            let host = hosts.get(k).map(String::as_str).unwrap_or_default();
            if !busy.insert(host) {
                if let Some(FwdRuntime::Reconnecting { retry_at, .. }) = self.fwd_rt.get_mut(k) {
                    *retry_at = now + Duration::from_secs(1);
                }
                continue;
            }
            self.fwd_rt.remove(k);
            self.start_forward_with(k, Some(attempt + 1));
            started = true;
        }
        !dead.is_empty() || started
    }

    /// Perbarui kecepatan forward yang berjalan; buang yang sudah berhenti.
    fn sample_forward_rates(&mut self, now: Instant) {
        use std::sync::atomic::Ordering;
        let rt = &self.fwd_rt;
        self.fwd_rate
            .retain(|id, _| matches!(rt.get(id), Some(FwdRuntime::Running(..))));
        for (id, r) in &self.fwd_rt {
            if let FwdRuntime::Running(run, _) = r {
                let s = &run.stats;
                self.fwd_rate.entry(id.clone()).or_default().sample(
                    s.bytes_in.load(Ordering::Relaxed),
                    s.bytes_out.load(Ordering::Relaxed),
                    now,
                );
            }
        }
    }

    /// Mulai rule auto-start. Per host hanya satu yang langsung mulai; sisanya
    /// menunggu koneksinya hidup lalu ikut memakai koneksi itu, sehingga
    /// host key dan password hanya ditanya sekali.
    pub(crate) fn autostart_forwards(&mut self) {
        let ids: Vec<String> = self
            .forward_ids()
            .into_iter()
            .filter(|id| self.forwards.forwards[id].auto_start)
            .collect();
        let mut first: Vec<String> = Vec::new();
        for id in ids {
            let host = self.forwards.forwards[&id].host.clone();
            match self.fwd_queue.get_mut(&host) {
                Some(q) => q.push(id),
                None => {
                    self.fwd_queue.insert(host, Vec::new());
                    first.push(id);
                }
            }
        }
        for id in first {
            self.start_forward(&id);
        }
    }

    /// Setelah rule `fid` selesai mencoba: bila berhasil, mulai semua rule
    /// yang menunggu host yang sama (koneksinya dipakai bersama); bila gagal
    /// (mis. login dibatalkan), rule yang menunggu ikut ditandai gagal agar
    /// user tidak ditanya berulang kali. Rule itu bisa dimulai manual.
    fn release_queue(&mut self, fid: &str, result: Result<(), String>) {
        let Some(host) = self.forwards.forwards.get(fid).map(|f| f.host.clone()) else {
            return;
        };
        let Some(queued) = self.fwd_queue.remove(&host) else {
            return;
        };
        for id in queued {
            match &result {
                Ok(()) => self.start_forward(&id),
                Err(e) => {
                    self.fwd_rt.insert(id, FwdRuntime::Failed(e.clone()));
                }
            }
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
                        Some(FwdRuntime::Starting { .. } | FwdRuntime::Reconnecting { .. }) => {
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
                        Err(e) => self.flash(format!("Failed to save: {e:#}"), true),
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
                .map(|f| (f, form.mode.clone(), form.socks_password()))
        };
        let Some(Modal::Forwards(p)) = &mut self.modal else {
            return;
        };
        let (fwd, mode, socks_pass) = match built {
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
        let vault_key = Forward::socks_vault_key(&fid);
        if fwd.socks_user().is_some() && socks_pass.is_none() && !self.vault.contains(&vault_key) {
            if let Some(form) = &mut p.form {
                form.error = Some("SOCKS password is required when a user is set".into());
            }
            return;
        }
        let exposed = fwd.open_without_auth().then(|| fwd.bind.clone());
        let has_user = fwd.socks_user().is_some();
        file.forwards.insert(fid.clone(), fwd);
        if let Err(e) = file.save(&self.paths.forwards_file()) {
            if let Some(form) = &mut p.form {
                form.error = Some(format!("Failed to save: {e:#}"));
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
        // Password SOCKS ke vault; bila vault terkunci / belum ada, buka
        // dialog vault (rahasia disimpan setelah dibuka).
        let mut vault_dialog = false;
        if !has_user {
            if self.vault.is_unlocked() && self.vault.contains(&vault_key) {
                let _ = self.vault.remove(&vault_key);
            }
        } else if let Some(pass) = socks_pass {
            if self.vault.is_unlocked() {
                if let Err(e) = self.vault.set(&vault_key, &pass) {
                    self.flash(format!("Failed to save to vault: {e:#}"), true);
                    return;
                }
            } else {
                let create = !self.vault.exists();
                self.modal = Some(Modal::Vault(
                    crate::vault_ui::VaultModal::new(create, vec![(vault_key, pass)])
                        .with_note("The SOCKS password will be stored in the vault (encrypted)."),
                ));
                vault_dialog = true;
            }
        }
        let restart = matches!(self.fwd_rt.get(&fid), Some(FwdRuntime::Running(..)));
        if restart && !vault_dialog {
            self.stop_forward(&fid);
            self.start_forward(&fid);
        }
        let name = self
            .forwards
            .forwards
            .get(&fid)
            .map(|f| f.name.clone())
            .unwrap_or_default();
        match exposed {
            Some(bind) => self.flash(
                format!(
                    "Forward \"{name}\" saved · SOCKS on {bind} is open with no authentication"
                ),
                true,
            ),
            None => self.flash(format!("Forward \"{name}\" saved"), false),
        }
    }

    fn delete_forward(&mut self, fid: &str) {
        self.stop_forward(fid);
        self.fwd_rt.remove(fid);
        let vault_key = Forward::socks_vault_key(fid);
        if self.vault.is_unlocked() && self.vault.contains(&vault_key) {
            let _ = self.vault.remove(&vault_key);
        }
        let mut file = self.forwards.clone();
        let name = file
            .forwards
            .remove(fid)
            .map(|f| f.name)
            .unwrap_or_default();
        match file.save(&self.paths.forwards_file()) {
            Ok(()) => {
                self.forwards = file;
                let len = self.forwards.forwards.len();
                if let Some(Modal::Forwards(p)) = &mut self.modal {
                    p.selected = p.selected.min(len.saturating_sub(1));
                }
                self.flash(format!("Forward \"{name}\" deleted"), false);
            }
            Err(e) => self.flash(format!("Failed to save: {e:#}"), true),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_backoff_schedule() {
        let secs: Vec<u64> = (0..8).map(|n| fwd_delay(n).as_secs()).collect();
        assert_eq!(secs, [2, 4, 8, 16, 32, 60, 60, 60]);
    }

    #[test]
    fn rate_from_counter_deltas() {
        let t0 = Instant::now();
        let sec = |n: u64| t0 + Duration::from_secs(n);
        let mut r = Rate::default();
        r.sample(0, 0, sec(0));
        assert!(!r.active(), "sampel pertama belum punya delta");
        r.sample(10_000, 2_000, sec(1));
        assert_eq!((r.down, r.up), (10_000.0, 2_000.0));
        r.sample(30_000, 2_000, sec(2));
        assert_eq!(r.down, 0.3 * 10_000.0 + 0.7 * 20_000.0);
        assert_eq!(r.up, 0.0, "arah tanpa trafik langsung 0");
        // Trafik berhenti: langsung 0.
        r.sample(30_000, 2_000, sec(3));
        assert!(!r.active());
    }

    #[test]
    fn rate_survives_counter_reset() {
        let t0 = Instant::now();
        let mut r = Rate::default();
        r.sample(50_000, 50_000, t0);
        // Forward dimulai ulang: counter kembali dari 0, bukan delta negatif.
        r.sample(100, 0, t0 + Duration::from_secs(1));
        assert_eq!(r.down, 100.0);
        assert_eq!(r.up, 0.0);
    }

    #[test]
    fn human_rate_units() {
        assert_eq!(human_rate(512.0), "512 B/s");
        assert_eq!(human_rate(1_572_864.0), "1.5 MB/s");
        assert_eq!(short_rate(512.0), "512B/s");
        assert_eq!(short_rate(40_960.0), "40.0K/s");
        assert_eq!(short_rate(204_800.0), "200K/s");
        assert_eq!(short_rate(2_516_582.0), "2.4M/s");
        // 1000–1023 KiB/s tidak tampil sebagai `1023K/s` (4 digit).
        assert_eq!(short_rate(1_040_000.0), "1.0M/s");
        assert_eq!(short_rate(1_000.0), "1.0K/s");
    }

    #[test]
    fn dynamic_spec_starts_without_auth() {
        let f = Forward {
            kind: ForwardKind::Dynamic,
            bind: "1080".into(),
            socks_user: Some("budi".into()),
            ..Default::default()
        };
        // Password diisi di task start (dari vault), bukan di sini.
        assert!(matches!(spec_of(&f), Ok(Spec::Dynamic { auth: None, .. })));
    }
}
