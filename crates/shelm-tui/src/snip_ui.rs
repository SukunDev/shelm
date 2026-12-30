//! Snippet: palette (cari, tempel, jalankan), pemilih host, dan pane hasil
//! eksekusi di banyak host.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent};
use shelm_core::{HostTarget, Snippet};
use shelm_ssh::Connection;
use shelm_term::input;

use crate::app::{App, Modal, View};
use crate::form::{Form, FormAction, FormMode};
use crate::hostlist::{Entry, Source, fuzzy_match};
use crate::layout::PaneId;
use crate::session::AppEvent;
use crate::tabs::PaneState;
use crate::textinput::LineInput;

pub struct HostPicker {
    pub sid: String,
    /// Script yang akan dijalankan (variabel sudah diisi).
    pub script: String,
    pub selected: usize,
    /// Kunci host yang dicentang.
    pub checked: BTreeSet<String>,
    /// Menunggu konfirmasi: jumlah host produksi yang dicentang (boleh 0
    /// bila hanya karena perintah berisiko).
    pub confirm_prod: Option<usize>,
    /// Pola berisiko di script (M48).
    pub risky: Vec<String>,
}

/// Teks pola berisiko untuk konfirmasi: `Risky command: rm -rf` /
/// `Risky commands: rm -rf, dd, mkfs +2 more` (M48).
pub(crate) fn risky_text(hits: &[String]) -> String {
    let shown: Vec<&str> = hits
        .iter()
        .take(3)
        .map(|h| if h == ":(){" { "fork bomb" } else { h.as_str() })
        .collect();
    let mut list = shown.join(", ");
    if hits.len() > 3 {
        list.push_str(&format!(" +{} more", hits.len() - 3));
    }
    let noun = if hits.len() == 1 {
        "Risky command"
    } else {
        "Risky commands"
    };
    format!("{noun}: {list}")
}

/// Snippet berisiko yang menunggu konfirmasi sebelum dijalankan di pane (M48).
pub struct RunConfirm {
    pub sid: String,
    pub action: RunAction,
    pub script: String,
    pub hits: Vec<String>,
}

/// Satu baris di panel snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnipRow {
    Folder {
        name: String,
        count: usize,
        open: bool,
    },
    Item(String),
}

impl SnipRow {
    pub fn id(&self) -> Option<&String> {
        match self {
            SnipRow::Item(id) => Some(id),
            SnipRow::Folder { .. } => None,
        }
    }
}

pub struct SnipPanel {
    pub filter: LineInput,
    pub filtering: bool,
    pub selected: usize,
    pub form: Option<Form>,
    pub confirm_delete: Option<String>,
    /// Konfirmasi perintah berisiko (M48).
    pub confirm_run: Option<RunConfirm>,
    pub picker: Option<HostPicker>,
    /// Form isian variabel `{{nama}}` sebelum snippet dijalankan.
    pub vars: Option<VarPrompt>,
    /// Dibuka dari tab sesi: mode tempel/jalan di pane tersedia.
    pub in_tab: bool,
}

/// Cara snippet dijalankan setelah variabelnya diisi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunAction {
    /// Tempel ke pane aktif tanpa Enter.
    Paste,
    /// Jalankan di pane aktif.
    Run,
    /// Jalankan di semua pane tab.
    RunAll,
    /// Pilih host, lalu jalankan paralel.
    MultiHost,
}

/// Form isian variabel snippet. Terpisah dari `Form` karena labelnya
/// (nama variabel) dinamis.
pub struct VarPrompt {
    pub sid: String,
    pub action: RunAction,
    pub names: Vec<String>,
    pub inputs: Vec<LineInput>,
    pub focus: usize,
    pub error: Option<String>,
}

impl VarPrompt {
    /// Nilai saat ini per nama variabel.
    pub fn values(&self) -> BTreeMap<String, String> {
        self.names
            .iter()
            .zip(&self.inputs)
            .map(|(n, i)| (n.clone(), i.text().to_string()))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Waiting,
    Connecting,
    Running,
    Done(Option<u32>),
    Failed(String),
}

pub struct HostRun {
    pub label: String,
    target: HostTarget,
    source: Source,
    pub output: Arc<Mutex<Vec<u8>>>,
    pub state: RunState,
    started: Option<Instant>,
    pub elapsed: Option<Duration>,
}

impl HostRun {
    pub fn ok(&self) -> bool {
        self.state == RunState::Done(Some(0))
    }

    /// Teks status seperti di layar: `exit 0`, `failed`, `running…`.
    pub fn status(&self) -> String {
        match &self.state {
            RunState::Waiting => "queued".into(),
            RunState::Connecting => "connecting…".into(),
            RunState::Running => "running…".into(),
            RunState::Done(Some(c)) => format!("exit {c}"),
            RunState::Done(None) => "no status".into(),
            RunState::Failed(_) => "failed".into(),
        }
    }

    /// Durasi `1.2s`, bila sudah selesai.
    pub fn took(&self) -> Option<String> {
        self.elapsed.map(|d| format!("{:.1}s", d.as_secs_f32()))
    }
}

/// Isi file hasil snippet: header, script, lalu output bersih per host.
pub fn render_run(run: &SnippetRun, saved_at: u64) -> String {
    let (ok, failed, total) = run.summary();
    let mut out = format!(
        "# shelm snippet run\n# snippet: {}\n# saved: {} UTC\n# result: {ok}/{total} ok",
        run.name,
        crate::private_fs::stamp(saved_at)
    );
    if failed > 0 {
        out.push_str(&format!(", {failed} failed"));
    }
    out.push_str("\n# script:\n");
    for l in run.script.trim_end().lines() {
        out.push_str(&format!("#   {l}\n"));
    }
    for h in &run.hosts {
        let t = &h.target;
        out.push_str(&format!(
            "\n==> {} ({}@{}:{}) · {}",
            h.label,
            t.user,
            t.host,
            t.port,
            h.status()
        ));
        if let Some(t) = h.took() {
            out.push_str(&format!(" · {t}"));
        }
        out.push('\n');
        let text = strip_ansi(&h.output.lock().map(|o| o.clone()).unwrap_or_default());
        out.push_str(&text);
        if !text.is_empty() && !text.ends_with('\n') {
            out.push('\n');
        }
        if let RunState::Failed(e) = &h.state {
            out.push_str(&format!("✖ {e}\n"));
        }
    }
    out
}

pub struct SnippetRun {
    pub name: String,
    pub script: String,
    pub hosts: Vec<HostRun>,
    pub selected: usize,
    /// Baris output yang digulir dari bawah (0 = paling bawah).
    pub scroll: u16,
}

impl SnippetRun {
    pub fn running(&self) -> bool {
        self.hosts.iter().any(|h| {
            matches!(
                h.state,
                RunState::Waiting | RunState::Connecting | RunState::Running
            )
        })
    }

    pub fn summary(&self) -> (usize, usize, usize) {
        let ok = self.hosts.iter().filter(|h| h.ok()).count();
        let failed = self
            .hosts
            .iter()
            .filter(|h| {
                matches!(h.state, RunState::Failed(_))
                    || matches!(h.state, RunState::Done(c) if c != Some(0))
            })
            .count();
        (ok, failed, self.hosts.len())
    }
}

/// (indeks host, target, buffer output, script).
type Job = (usize, HostTarget, Arc<Mutex<Vec<u8>>>, String);

pub struct SnipEvent {
    pub idx: usize,
    pub state: RunState,
    pub ctx: Option<PaneId>,
}

/// Host yang dianggap produksi: tag atau grup mengandung "prod", atau warna
/// host merah (M25).
pub(crate) fn is_prod(e: &Entry) -> bool {
    e.host
        .tags
        .iter()
        .any(|t| t.to_lowercase().contains("prod"))
        || e.group_label.to_lowercase().contains("prod")
        || e.target.color.is_some_and(|c| c.is_red())
}

fn key_of(src: &Source) -> String {
    src.id().to_string()
}

/// Buang escape sequence ANSI dan CR agar output enak dibaca.
pub fn strip_ansi(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x1b' => match it.next() {
                Some('[') => {
                    for n in it.by_ref() {
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(n) = it.next() {
                        if n == '\x07' || (n == '\x1b' && it.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => {
                if it.peek() != Some(&'\n') {
                    // CR tunggal (progress bar): mulai ulang baris.
                    if let Some(pos) = out.rfind('\n') {
                        out.truncate(pos + 1);
                    } else {
                        out.clear();
                    }
                }
            }
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn snippet_rows(
    snippets: &std::collections::BTreeMap<String, Snippet>,
    collapsed: &[String],
    filter: &str,
) -> Vec<SnipRow> {
    let q = filter.trim().to_lowercase();
    let mut ids: Vec<&String> = snippets
        .iter()
        .filter(|(_, s)| {
            q.is_empty()
                || fuzzy_match(
                    &q,
                    &format!(
                        "{} {} {} {}",
                        s.folder().unwrap_or_default(),
                        s.name,
                        s.tags.join(" "),
                        s.script
                    )
                    .to_lowercase(),
                )
        })
        .map(|(id, _)| id)
        .collect();
    let key = |id: &String| {
        let s = &snippets[id];
        let f = s.folder().map(str::to_lowercase);
        (f.is_none(), f, s.name.to_lowercase())
    };
    ids.sort_by_key(|id| key(id));
    let any_folder = ids.iter().any(|id| snippets[*id].folder().is_some());
    let mut rows = Vec::new();
    let mut cur: Option<&str> = None;
    let mut open = true;
    for id in &ids {
        let folder = snippets[*id].folder();
        if any_folder && folder != cur {
            cur = folder;
            if let Some(f) = folder {
                let count = ids
                    .iter()
                    .filter(|i| snippets[**i].folder() == Some(f))
                    .count();
                open = !q.is_empty() || !collapsed.iter().any(|c| c == f);
                rows.push(SnipRow::Folder {
                    name: f.to_string(),
                    count,
                    open,
                });
            } else {
                open = true;
            }
        }
        if open {
            rows.push(SnipRow::Item((*id).clone()));
        }
    }
    rows
}

impl App {
    /// Baris panel snippet: header folder lalu isinya, urut folder lalu
    /// nama; snippet tanpa folder di akhir. Folder yang dilipat hanya
    /// menampilkan header-nya, kecuali saat mencari (semua terbuka).
    pub(crate) fn snippet_rows(&self, filter: &str) -> Vec<SnipRow> {
        snippet_rows(
            &self.snippets.snippets,
            &self.snippet_vars.collapsed,
            filter,
        )
    }

    /// Lipat / buka folder snippet; disimpan di `snippet-vars.json`.
    fn set_folder_open(&mut self, name: &str, open: bool) {
        let c = &mut self.snippet_vars.collapsed;
        let was = c.iter().any(|f| f == name);
        if open == !was {
            return;
        }
        if open {
            c.retain(|f| f != name);
        } else {
            c.push(name.to_string());
            c.sort();
        }
        if let Err(e) = self.snippet_vars.save(&self.paths.snippet_vars_file()) {
            tracing::warn!(error = %e, "gagal menyimpan status folder snippet");
        }
    }

    pub(crate) fn open_snippets(&mut self) {
        let in_tab = self.live_session().is_some();
        self.modal = Some(Modal::Snippets(Box::new(SnipPanel {
            filter: LineInput::default(),
            filtering: false,
            selected: 0,
            form: None,
            confirm_delete: None,
            confirm_run: None,
            picker: None,
            vars: None,
            in_tab,
        })));
    }

    fn host_names(&self, keys: &[String]) -> Vec<String> {
        keys.iter()
            .map(|k| {
                self.list
                    .entries
                    .iter()
                    .find(|e| key_of(&e.source) == *k)
                    .map(|e| e.host.name.clone())
                    .unwrap_or_else(|| k.clone())
            })
            .collect()
    }

    fn find_host_by_name(&self, n: &str) -> Option<String> {
        let n = n.trim();
        self.list
            .entries
            .iter()
            .find(|e| {
                e.host.name.eq_ignore_ascii_case(n) || key_of(&e.source).eq_ignore_ascii_case(n)
            })
            .map(|e| key_of(&e.source))
    }

    /// Entri host yang bisa dipilih untuk eksekusi (tanpa error konfigurasi).
    pub(crate) fn pickable_hosts(&self) -> Vec<&Entry> {
        self.list
            .entries
            .iter()
            .filter(|e| e.error.is_none())
            .collect()
    }

    pub(crate) fn snippets_key(&mut self, k: KeyEvent) {
        let rows = match &self.modal {
            Some(Modal::Snippets(p)) => self.snippet_rows(p.filter.text()),
            _ => return,
        };
        let Some(Modal::Snippets(p)) = &mut self.modal else {
            return;
        };

        if let Some(form) = &mut p.form {
            match form.handle_key(&k) {
                FormAction::Submit => self.save_snippet_form(),
                FormAction::Cancel => p.form = None,
                FormAction::None => {}
            }
            return;
        }
        if p.vars.is_some() {
            self.var_prompt_key(k);
            return;
        }
        if p.picker.is_some() {
            self.picker_key(k);
            return;
        }
        if let Some(c) = p.confirm_run.take() {
            // Hanya `y` yang menjalankan: Enter tidak, agar tidak terlewat.
            match k.code {
                KeyCode::Char('y') => {
                    self.run_in_panes(&c.sid, &c.script, true, c.action == RunAction::RunAll)
                }
                KeyCode::Char('n') | KeyCode::Esc => {}
                _ => self.flash("Snippet not run · press y to confirm", false),
            }
            return;
        }
        if let Some(sid) = p.confirm_delete.take() {
            if matches!(k.code, KeyCode::Char('y') | KeyCode::Enter) {
                let mut file = self.snippets.clone();
                let name = file
                    .snippets
                    .remove(&sid)
                    .map(|s| s.name)
                    .unwrap_or_default();
                match file.save(&self.paths.snippets_file()) {
                    Ok(()) => {
                        self.snippets = file;
                        self.flash(format!("Snippet \"{name}\" deleted"), false);
                    }
                    Err(e) => self.flash(format!("Failed to save: {e:#}"), true),
                }
            }
            return;
        }
        if p.filtering {
            match k.code {
                KeyCode::Esc => {
                    p.filter.clear();
                    p.filtering = false;
                }
                KeyCode::Enter | KeyCode::Down => p.filtering = false,
                _ => {
                    p.filter.handle_key(&k);
                    p.selected = 0;
                }
            }
            return;
        }

        let len = rows.len();
        let sel = rows.get(p.selected).and_then(SnipRow::id).cloned();
        let in_tab = p.in_tab;
        // Di header folder: Enter / Space / l membuka-menutup, h menutup.
        if let Some(SnipRow::Folder { name, open, .. }) = rows.get(p.selected) {
            if k.code == KeyCode::Char('n') {
                let sn = Snippet {
                    folder: Some(name.clone()),
                    ..Default::default()
                };
                p.form = Some(Form::snippet(&sn, &[], FormMode::New));
                return;
            }
            let want = match k.code {
                KeyCode::Enter | KeyCode::Char(' ') => Some(!open),
                KeyCode::Char('l') | KeyCode::Right => Some(true),
                KeyCode::Char('h') | KeyCode::Left => Some(false),
                _ => None,
            };
            if let Some(w) = want {
                let name = name.clone();
                self.set_folder_open(&name, w);
                return;
            }
        }
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
            KeyCode::Char('/') => p.filtering = true,
            KeyCode::Char('j') | KeyCode::Down if len > 0 => {
                p.selected = (p.selected + 1).min(len - 1)
            }
            KeyCode::Char('k') | KeyCode::Up => p.selected = p.selected.saturating_sub(1),
            KeyCode::Char('n') => {
                p.form = Some(Form::snippet(&Snippet::default(), &[], FormMode::New))
            }
            KeyCode::Char('e') => {
                if let Some(sid) = sel {
                    let sn = self.snippets.snippets[&sid].clone();
                    let names = self.host_names(&sn.hosts);
                    if let Some(Modal::Snippets(p)) = &mut self.modal {
                        p.form = Some(Form::snippet(&sn, &names, FormMode::Edit(sid)));
                    }
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => p.confirm_delete = sel,
            KeyCode::Char('p') if in_tab => {
                if let Some(sid) = sel {
                    self.begin_run(&sid, RunAction::Paste);
                }
            }
            KeyCode::Enter if in_tab => {
                if let Some(sid) = sel {
                    self.begin_run(&sid, RunAction::Run);
                }
            }
            KeyCode::Char('a') if in_tab => {
                if let Some(sid) = sel {
                    self.begin_run(&sid, RunAction::RunAll);
                }
            }
            KeyCode::Enter | KeyCode::Char('m') => {
                if let Some(sid) = sel {
                    self.begin_run(&sid, RunAction::MultiHost);
                }
            }
            _ => {}
        }
    }

    /// Mulai menjalankan snippet: bila punya variabel, tampilkan form isian
    /// dulu (diisi nilai terakhir, lalu default); bila tidak, langsung jalan.
    fn begin_run(&mut self, sid: &str, action: RunAction) {
        let Some(sn) = self.snippets.snippets.get(sid) else {
            return;
        };
        let vars = sn.vars();
        if vars.is_empty() {
            let script = sn.script.clone();
            self.dispatch_run(sid, action, script);
            return;
        }
        let last = self.snippet_vars.snippets.get(sid);
        let inputs = vars
            .iter()
            .map(|v| {
                let text = last
                    .and_then(|m| m.get(&v.name))
                    .or(v.default.as_ref())
                    .cloned()
                    .unwrap_or_default();
                LineInput::new(text)
            })
            .collect();
        if let Some(Modal::Snippets(p)) = &mut self.modal {
            p.vars = Some(VarPrompt {
                sid: sid.to_string(),
                action,
                names: vars.into_iter().map(|v| v.name).collect(),
                inputs,
                focus: 0,
                error: None,
            });
        }
    }

    /// Jalankan script (variabel sudah diisi) sesuai `action`.
    fn dispatch_run(&mut self, sid: &str, action: RunAction, script: String) {
        // Perintah berisiko (M48): tanya dulu sebelum benar-benar dijalankan.
        // Tempel tidak menjalankan apa-apa, jadi tidak ditanya.
        if matches!(action, RunAction::Run | RunAction::RunAll) {
            let hits = shelm_core::snippets::risky_hits(&script, &self.settings.risky_patterns());
            if !hits.is_empty() {
                if let Some(Modal::Snippets(p)) = &mut self.modal {
                    p.confirm_run = Some(RunConfirm {
                        sid: sid.to_string(),
                        action,
                        script,
                        hits,
                    });
                }
                return;
            }
        }
        match action {
            RunAction::Paste => self.run_in_panes(sid, &script, false, false),
            RunAction::Run => self.run_in_panes(sid, &script, true, false),
            RunAction::RunAll => self.run_in_panes(sid, &script, true, true),
            RunAction::MultiHost => self.open_picker(sid, script),
        }
    }

    fn var_prompt_key(&mut self, k: KeyEvent) {
        let Some(Modal::Snippets(p)) = &mut self.modal else {
            return;
        };
        let Some(vp) = &mut p.vars else { return };
        let n = vp.inputs.len();
        match k.code {
            KeyCode::Esc => p.vars = None,
            KeyCode::Tab | KeyCode::Down => vp.focus = (vp.focus + 1) % n,
            KeyCode::BackTab | KeyCode::Up => vp.focus = (vp.focus + n - 1) % n,
            KeyCode::Enter => self.submit_vars(),
            _ => {
                vp.error = None;
                vp.inputs[vp.focus].handle_key(&k);
            }
        }
    }

    /// Validasi isian, ingat nilainya, lalu jalankan snippet.
    fn submit_vars(&mut self) {
        let Some(Modal::Snippets(p)) = &mut self.modal else {
            return;
        };
        let Some(vp) = &mut p.vars else { return };
        // Nilai kosong ditolak: perintah seperti `rm -rf /{{dir}}` jangan
        // sampai jalan dengan bagian yang hilang.
        if let Some(i) = vp.inputs.iter().position(|i| i.text().trim().is_empty()) {
            vp.error = Some(format!("{} is empty", vp.names[i]));
            vp.focus = i;
            return;
        }
        let values = vp.values();
        let (sid, action) = (vp.sid.clone(), vp.action);
        p.vars = None;
        let Some(sn) = self.snippets.snippets.get(&sid) else {
            return;
        };
        let script = sn.render(&values);
        self.snippet_vars.snippets.insert(sid.clone(), values);
        if let Err(e) = self.snippet_vars.save(&self.paths.snippet_vars_file()) {
            tracing::warn!(error = %e, "gagal menyimpan nilai variabel snippet");
        }
        self.dispatch_run(&sid, action, script);
    }

    /// Tempel (`execute = false`) atau jalankan script di pane aktif / semua pane tab.
    fn run_in_panes(&mut self, sid: &str, script: &str, execute: bool, all: bool) {
        let Some(sn) = self.snippets.snippets.get(sid).cloned() else {
            return;
        };
        let Some(tab) = self.active_tab() else { return };
        let targets: Vec<_> = if all {
            tab.panes.iter().filter_map(|p| p.session()).collect()
        } else {
            tab.focused()
                .and_then(|p| p.session())
                .into_iter()
                .collect()
        };
        let n = targets.len();
        for s in targets {
            s.backend.scroll(0);
            let bytes = if execute {
                format!("{}\r", shelm_core::snippets::typed(script)).into_bytes()
            } else {
                input::encode_paste(script.trim_end_matches('\n'), &s.backend.input_mode())
            };
            s.send_input(bytes);
        }
        self.modal = None;
        let what = match (execute, all) {
            (false, _) => "pasted".to_string(),
            (true, false) => "ran".to_string(),
            (true, true) => format!("ran in {}", crate::plural(n, "pane", "")),
        };
        self.flash(format!("Snippet \"{}\" {what}", sn.name), false);
    }

    fn open_picker(&mut self, sid: &str, script: String) {
        let Some(sn) = self.snippets.snippets.get(sid) else {
            return;
        };
        let mut checked: BTreeSet<String> = sn.hosts.iter().cloned().collect();
        if checked.is_empty() {
            // Default: host terpilih di daftar, atau host pane aktif.
            let current = match self.view {
                View::Hosts => self.list.selected_entry().map(|e| key_of(&e.source)),
                View::Tab(_) => self
                    .active_tab()
                    .and_then(|t| t.focused())
                    .map(|p| key_of(&p.source)),
            };
            checked.extend(current);
        }
        let risky = shelm_core::snippets::risky_hits(&script, &self.settings.risky_patterns());
        if let Some(Modal::Snippets(p)) = &mut self.modal {
            p.picker = Some(HostPicker {
                sid: sid.to_string(),
                script,
                selected: 0,
                checked,
                confirm_prod: None,
                risky,
            });
        }
    }

    fn picker_key(&mut self, k: KeyEvent) {
        let hosts: Vec<(String, bool)> = self
            .pickable_hosts()
            .iter()
            .map(|e| (key_of(&e.source), is_prod(e)))
            .collect();
        let Some(Modal::Snippets(p)) = &mut self.modal else {
            return;
        };
        let Some(pk) = &mut p.picker else { return };
        if pk.confirm_prod.is_some() {
            pk.confirm_prod = None;
            match k.code {
                KeyCode::Char('y') => self.launch_picker(),
                KeyCode::Char('n') | KeyCode::Esc => {}
                _ => self.flash("Snippet not run · press y to confirm", false),
            }
            return;
        }
        let len = hosts.len();
        match k.code {
            KeyCode::Esc => p.picker = None,
            KeyCode::Char('j') | KeyCode::Down if len > 0 => {
                pk.selected = (pk.selected + 1).min(len - 1)
            }
            KeyCode::Char('k') | KeyCode::Up => pk.selected = pk.selected.saturating_sub(1),
            KeyCode::Char(' ') => {
                if let Some((key, _)) = hosts.get(pk.selected) {
                    if !pk.checked.remove(key) {
                        pk.checked.insert(key.clone());
                    }
                    pk.selected = (pk.selected + 1).min(len.saturating_sub(1));
                }
            }
            KeyCode::Char('a') => {
                if pk.checked.len() == len {
                    pk.checked.clear();
                } else {
                    pk.checked = hosts.iter().map(|(k, _)| k.clone()).collect();
                }
            }
            KeyCode::Enter => {
                let prod = hosts
                    .iter()
                    .filter(|(k, prod)| *prod && pk.checked.contains(k))
                    .count();
                if pk.checked.is_empty() {
                } else if prod > 0 || !pk.risky.is_empty() {
                    pk.confirm_prod = Some(prod);
                } else {
                    self.launch_picker();
                }
            }
            _ => {}
        }
    }

    /// Jalankan snippet di host yang dicentang, di tab hasil baru.
    fn launch_picker(&mut self) {
        let Some(Modal::Snippets(p)) = &mut self.modal else {
            return;
        };
        let Some(pk) = p.picker.take() else { return };
        let Some(sn) = self.snippets.snippets.get(&pk.sid).cloned() else {
            return;
        };
        self.modal = None;
        let hosts: Vec<HostRun> = self
            .list
            .entries
            .iter()
            .filter(|e| e.error.is_none() && pk.checked.contains(&key_of(&e.source)))
            .map(|e| HostRun {
                label: e.host.name.clone(),
                target: e.target.clone(),
                source: e.source.clone(),
                output: Arc::default(),
                state: RunState::Waiting,
                started: None,
                elapsed: None,
            })
            .collect();
        let run = SnippetRun {
            name: sn.name.clone(),
            script: pk.script,
            hosts,
            selected: 0,
            scroll: 0,
        };
        let id = self.open_result_pane(run);
        self.start_snippet_hosts(id, None);
    }

    /// Mulai eksekusi untuk host (semua, atau hanya indeks tertentu).
    pub(crate) fn start_snippet_hosts(&mut self, pane: PaneId, only: Option<Vec<usize>>) {
        let shared: Vec<Option<Arc<Connection>>>;
        let jobs: Vec<Job>;
        {
            let Some(run) = self.snippet_run(pane) else {
                return;
            };
            let idxs: Vec<usize> = only.unwrap_or_else(|| (0..run.hosts.len()).collect());
            jobs = idxs
                .iter()
                .map(|&i| {
                    let h = &run.hosts[i];
                    (i, h.target.clone(), h.output.clone(), run.script.clone())
                })
                .collect();
            let sources: Vec<Source> = idxs.iter().map(|&i| run.hosts[i].source.clone()).collect();
            shared = sources.iter().map(|s| self.shared_conn_for(s)).collect();
        }
        if let Some(run) = self.snippet_run_mut(pane) {
            for (i, ..) in &jobs {
                let h = &mut run.hosts[*i];
                h.state = RunState::Waiting;
                h.output.lock().unwrap().clear();
                h.elapsed = None;
                h.started = None;
            }
        }
        let sem = Arc::new(tokio::sync::Semaphore::new(
            self.settings.snippet_parallel(),
        ));
        for ((idx, target, out, script), conn) in jobs.into_iter().zip(shared) {
            let ctx = self.next_id;
            self.next_id += 1;
            let prompter = self.prompter.with_context(ctx);
            let known_hosts = self.paths.known_hosts();
            let tx = self.tx.clone();
            let sem = sem.clone();
            tokio::spawn(async move {
                let _permit = sem.acquire().await;
                let send = |state: RunState, ctx: Option<PaneId>| {
                    let tx = tx.clone();
                    async move {
                        let _ = tx
                            .send(AppEvent::Snippet(pane, SnipEvent { idx, state, ctx }))
                            .await;
                    }
                };
                let conn = match conn {
                    Some(c) => c,
                    None => {
                        send(RunState::Connecting, None).await;
                        match shelm_ssh::connect(&target, known_hosts, prompter).await {
                            Ok(c) => Arc::new(c),
                            Err(e) => return send(RunState::Failed(format!("{e:#}")), None).await,
                        }
                    }
                };
                send(RunState::Running, Some(ctx)).await;
                let state = match shelm_ssh::exec::exec(&conn, &script, out).await {
                    Ok(status) => RunState::Done(status),
                    Err(e) => RunState::Failed(format!("{e:#}")),
                };
                send(state, None).await;
                if Arc::strong_count(&conn) == 1 {
                    shelm_ssh::disconnect(&conn).await;
                }
            });
        }
    }

    fn shared_conn_for(&self, src: &Source) -> Option<Arc<Connection>> {
        self.tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|p| &p.source == src)
            .find_map(|p| p.state.conn().filter(|c| !c.is_closed()).cloned())
    }

    fn snippet_run(&self, id: PaneId) -> Option<&SnippetRun> {
        let (ti, pi) = self.locate(id)?;
        match &self.tabs[ti].panes[pi].state {
            PaneState::Snippet(r) => Some(r),
            _ => None,
        }
    }

    fn snippet_run_mut(&mut self, id: PaneId) -> Option<&mut SnippetRun> {
        match &mut self.pane_mut(id)?.state {
            PaneState::Snippet(r) => Some(r),
            _ => None,
        }
    }

    pub(crate) fn any_snippet_running(&self) -> bool {
        self.tabs
            .iter()
            .flat_map(|t| &t.panes)
            .any(|p| matches!(&p.state, PaneState::Snippet(r) if r.running()))
    }

    pub(crate) fn on_snippet_event(&mut self, pane: PaneId, ev: SnipEvent) {
        let mut flash = None;
        if let Some(run) = self.snippet_run_mut(pane)
            && let Some(h) = run.hosts.get_mut(ev.idx)
        {
            if ev.state == RunState::Running {
                h.started = Some(Instant::now());
            }
            if matches!(ev.state, RunState::Done(_) | RunState::Failed(_)) {
                h.elapsed = h.started.map(|s| s.elapsed());
            }
            h.state = ev.state;
            if !run.running() {
                let (ok, failed, total) = run.summary();
                let mut msg = format!("Snippet \"{}\": {ok}/{total} ok", run.name);
                if failed > 0 {
                    msg.push_str(&format!(", {failed} failed"));
                }
                flash = Some((msg, failed > 0));
            }
        }
        if let Some(ctx) = ev.ctx {
            self.save_pending_for(ctx);
        }
        if let Some((m, e)) = flash {
            self.flash(m, e);
        }
    }

    /// Tampilkan output host ke-`i` (klik di daftar host).
    pub(crate) fn select_snippet_host(&mut self, pane: PaneId, i: usize) {
        if let Some(run) = self.snippet_run_mut(pane)
            && i < run.hosts.len()
        {
            run.selected = i;
            run.scroll = 0;
        }
    }

    pub(crate) fn snippet_pane_key(&mut self, pane: PaneId, k: KeyEvent) {
        let mut rerun = None;
        let mut save = false;
        let mut note: Option<&str> = None;
        {
            let Some(run) = self.snippet_run_mut(pane) else {
                return;
            };
            let n = run.hosts.len();
            match k.code {
                KeyCode::Char('s') => save = true,
                KeyCode::Char('j') | KeyCode::Down if n > 0 => {
                    run.selected = (run.selected + 1).min(n - 1);
                    run.scroll = 0;
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    run.selected = run.selected.saturating_sub(1);
                    run.scroll = 0;
                }
                KeyCode::PageUp => run.scroll = run.scroll.saturating_add(10),
                KeyCode::PageDown => run.scroll = run.scroll.saturating_sub(10),
                KeyCode::Char('g') => run.scroll = u16::MAX,
                KeyCode::Char('G') => run.scroll = 0,
                KeyCode::Char('R') if run.running() => {
                    note = Some("Wait for all hosts to finish, then press R again")
                }
                KeyCode::Char('R') => {
                    let failed: Vec<usize> = (0..n).filter(|&i| !run.hosts[i].ok()).collect();
                    if failed.is_empty() {
                        note = Some("Nothing to retry");
                    } else {
                        rerun = Some(failed);
                    }
                }
                _ => {}
            }
        }
        if let Some(n) = note {
            self.flash(n, true);
        }
        if save {
            self.save_snippet_run(pane);
        }
        if let Some(idxs) = rerun {
            self.start_snippet_hosts(pane, Some(idxs));
        }
    }

    /// `s` di tab hasil: simpan output semua host ke
    /// `~/.local/state/shelm/snippet-runs/` (0600).
    fn save_snippet_run(&mut self, pane: PaneId) {
        let Some(run) = self.snippet_run(pane) else {
            return;
        };
        if run.running() {
            return self.flash("Wait for all hosts to finish, then press s again", true);
        }
        let now = crate::specs_ui::now_secs();
        let body = render_run(run, now);
        let base = format!(
            "{}-{}",
            crate::private_fs::file_stamp(now),
            crate::private_fs::safe_name(&shelm_core::hosts::slug(&run.name))
        );
        let dir = self.paths.snippet_runs_dir();
        let res = crate::private_fs::create_unique(&dir, &base, "txt").and_then(|(mut f, path)| {
            use std::io::Write;
            f.write_all(body.as_bytes())?;
            f.sync_all()?;
            Ok(path)
        });
        match res {
            Ok(path) => {
                let path = crate::ui::short_path(&path.display().to_string(), 60);
                self.flash(format!("Results saved: {path}"), false);
            }
            Err(e) => self.flash(format!("Failed to save results: {e}"), true),
        }
    }

    fn save_snippet_form(&mut self) {
        let built = {
            let Some(Modal::Snippets(p)) = &self.modal else {
                return;
            };
            let Some(form) = &p.form else { return };
            form.build_snippet(|n| self.find_host_by_name(n))
                .map(|s| (s, form.mode.clone()))
        };
        let Some(Modal::Snippets(p)) = &mut self.modal else {
            return;
        };
        let (sn, mode) = match built {
            Ok(x) => x,
            Err(e) => {
                if let Some(f) = &mut p.form {
                    f.error = Some(e);
                }
                return;
            }
        };
        let mut file = self.snippets.clone();
        let sid = match &mode {
            FormMode::Edit(id) => id.clone(),
            _ => file.new_id(&sn.name),
        };
        file.snippets.insert(sid.clone(), sn);
        if let Err(e) = file.save(&self.paths.snippets_file()) {
            if let Some(f) = &mut p.form {
                f.error = Some(format!("Failed to save: {e:#}"));
            }
            return;
        }
        p.form = None;
        p.filter.clear();
        self.snippets = file;
        // Folder snippet yang baru disimpan dibuka agar terlihat.
        if let Some(f) = self.snippets.snippets[&sid].folder().map(str::to_string) {
            self.set_folder_open(&f, true);
        }
        if let Some(pos) = self
            .snippet_rows("")
            .iter()
            .position(|r| r.id() == Some(&sid))
            && let Some(Modal::Snippets(p)) = &mut self.modal
        {
            p.selected = pos;
        }
        let name = self.snippets.snippets[&sid].name.clone();
        self.flash(format!("Snippet \"{name}\" saved"), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_rows_folders_collapse_and_filter() {
        let mk = |name: &str, folder: Option<&str>| Snippet {
            name: name.into(),
            script: "true\n".into(),
            folder: folder.map(str::to_string),
            ..Default::default()
        };
        let mut m = std::collections::BTreeMap::new();
        m.insert("b".to_string(), mk("Backup", Some("db")));
        m.insert("p".to_string(), mk("Prune", Some("docker/")));
        m.insert("u".to_string(), mk("Uptime", None));
        m.insert("v".to_string(), mk("Vacuum", Some("db")));
        let rows = snippet_rows(&m, &[], "");
        let shape: Vec<String> = rows
            .iter()
            .map(|r| match r {
                SnipRow::Folder { name, count, open } => format!("[{name} {count} {open}]"),
                SnipRow::Item(id) => id.clone(),
            })
            .collect();
        assert_eq!(
            shape,
            ["[db 2 true]", "b", "v", "[docker 1 true]", "p", "u"]
        );
        // Folder dilipat: hanya header.
        let rows = snippet_rows(&m, &["db".into()], "");
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[0],
            SnipRow::Folder {
                name: "db".into(),
                count: 2,
                open: false
            }
        );
        assert_eq!(
            rows[1],
            SnipRow::Folder {
                name: "docker".into(),
                count: 1,
                open: true
            }
        );
        // Mencari membuka semua folder, dan nama folder ikut dicari.
        let rows = snippet_rows(&m, &["db".into()], "db");
        assert_eq!(rows.iter().filter_map(SnipRow::id).count(), 2);
        // Tanpa folder sama sekali: tanpa header.
        m.retain(|k, _| k == "u");
        assert_eq!(snippet_rows(&m, &[], ""), [SnipRow::Item("u".into())]);
    }

    fn host(label: &str, state: RunState, out: &[u8], secs: Option<f32>) -> HostRun {
        HostRun {
            label: label.into(),
            target: HostTarget::default(),
            source: Source::Shelm(label.into()),
            output: Arc::new(Mutex::new(out.to_vec())),
            state,
            started: None,
            elapsed: secs.map(Duration::from_secs_f32),
        }
    }

    #[test]
    fn rendered_run_matches_screen_text() {
        let run = SnippetRun {
            name: "Check disk".into(),
            script: "df -h /\nuptime\n".into(),
            hosts: vec![
                host(
                    "web",
                    RunState::Done(Some(0)),
                    b"\x1b[1mok\x1b[0m\r\n",
                    Some(0.4),
                ),
                host("db", RunState::Done(Some(3)), b"10%\r100%", Some(1.25)),
                host("old", RunState::Failed("timed out".into()), b"", None),
            ],
            selected: 0,
            scroll: 0,
        };
        assert_eq!(
            render_run(&run, 1_766_000_000),
            "# shelm snippet run\n# snippet: Check disk\n# saved: 2025-12-17 19:33:20 UTC\n\
             # result: 1/3 ok, 2 failed\n# script:\n#   df -h /\n#   uptime\n\
             \n==> web (@:0) · exit 0 · 0.4s\nok\n\
             \n==> db (@:0) · exit 3 · 1.2s\n100%\n\
             \n==> old (@:0) · failed\n✖ timed out\n"
        );
    }

    #[test]
    fn strip_ansi_sequences() {
        assert_eq!(strip_ansi(b"\x1b[1;31mERR\x1b[0m ok\r\n"), "ERR ok\n");
        assert_eq!(strip_ansi(b"\x1b]0;title\x07x"), "x");
        assert_eq!(strip_ansi(b"10%\r50%\r100%\ndone"), "100%\ndone");
        assert_eq!(strip_ansi(b"a\tb\x08c"), "a\tbc");
    }
}

#[cfg(test)]
mod m48_tests {
    use super::risky_text;

    #[test]
    fn risky_text_singular_plural_and_more() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(risky_text(&v(&["rm -rf"])), "Risky command: rm -rf");
        assert_eq!(
            risky_text(&v(&["rm -rf", "reboot"])),
            "Risky commands: rm -rf, reboot"
        );
        assert_eq!(
            risky_text(&v(&["rm -rf", "dd", ":(){", "mkfs", "halt"])),
            "Risky commands: rm -rf, dd, fork bomb +2 more"
        );
    }
}
