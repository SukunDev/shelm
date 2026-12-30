//! Dialog workspace: yang terbuka dan yang tersimpan dalam satu daftar (M58),
//! serta membuka susunan tersimpan (M21). Host yang sudah tersambung memakai
//! koneksinya (tanpa login ulang); host lain disambung lewat mesin sambung
//! ulang dengan satu login per host.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use shelm_core::workspaces::{Layout, parse_layout};
use shelm_core::{Workspace, WsPane, WsTab};
use shelm_ssh::Connection;
use tokio::time::Instant;

use crate::app::{App, Modal, View};
use crate::form::{Form, FormAction};
use crate::layout::{Node, PaneId, SplitDir};
use crate::reconnect::{Lost, Resume};
use crate::spaces::SpaceId;
use crate::tabs::{CwdSource, Pane, PaneKind, PaneState, Tab};

const NOTHING_TO_SAVE: &str =
    "Nothing to save in this workspace: open a terminal or SFTP tab first";

/// Satu baris di dialog: workspace yang terbuka, atau yang tersimpan dan
/// belum dibuka (M58).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsRow {
    Live(SpaceId),
    Saved(String),
}

pub enum WsConfirm {
    /// Hapus salinan tersimpan (id di `workspaces.toml`).
    Delete(String),
    /// Timpa salinan tersimpan dengan tab workspace ini.
    Overwrite(SpaceId),
    /// Tutup workspace yang masih punya sesi.
    Close(SpaceId),
}

pub struct WsPanel {
    pub selected: usize,
    /// Form ganti nama untuk baris ini.
    pub form: Option<Form>,
    pub renaming: Option<WsRow>,
    pub confirm: Option<WsConfirm>,
}

/// Pane yang ikut disimpan: terminal dan SFTP (bukan hasil snippet).
fn savable(p: &Pane) -> bool {
    matches!(p.kind, PaneKind::Terminal | PaneKind::Sftp)
}

/// Layout live → layout ringkas, dengan indeks dari `index`.
fn to_layout(n: &Node, index: &HashMap<PaneId, usize>) -> Option<Layout> {
    Some(match n {
        Node::Leaf(id) => Layout::Pane(*index.get(id)?),
        Node::Split { dir, ratio, a, b } => Layout::Split {
            vertical: *dir == SplitDir::Vertical,
            pct: ((*ratio as u32 + 5) / 10).clamp(5, 95) as u8,
            a: Box::new(to_layout(a, index)?),
            b: Box::new(to_layout(b, index)?),
        },
    })
}

/// Layout ringkas → layout live. Pane yang tidak dibuka (`None`, mis. host
/// dihapus) dibuang dan pasangannya mengambil tempatnya.
fn to_node(l: &Layout, ids: &[Option<PaneId>]) -> Option<Node> {
    match l {
        Layout::Pane(i) => ids.get(*i).copied().flatten().map(Node::Leaf),
        Layout::Split {
            vertical,
            pct,
            a,
            b,
        } => match (to_node(a, ids), to_node(b, ids)) {
            (Some(a), Some(b)) => Some(Node::Split {
                dir: if *vertical {
                    SplitDir::Vertical
                } else {
                    SplitDir::Horizontal
                },
                ratio: (*pct as u16 * 10).clamp(50, 950),
                a: Box::new(a),
                b: Box::new(b),
            }),
            (a, b) => a.or(b),
        },
    }
}

impl App {
    /// Yang terbuka lebih dulu (urutan `^a (` `)`), lalu yang tersimpan dan
    /// belum dibuka, menurut nama.
    pub(crate) fn workspace_rows(&self) -> Vec<WsRow> {
        let mut saved: Vec<&String> = self
            .workspaces
            .workspaces
            .keys()
            .filter(|id| self.spaces.iter().all(|s| s.saved.as_ref() != Some(id)))
            .collect();
        saved.sort_by_key(|id| self.workspaces.workspaces[*id].name.to_lowercase());
        self.spaces
            .iter()
            .map(|s| WsRow::Live(s.id))
            .chain(saved.into_iter().map(|id| WsRow::Saved(id.clone())))
            .collect()
    }

    pub(crate) fn space_name(&self, id: SpaceId) -> &str {
        self.spaces
            .iter()
            .find(|s| s.id == id)
            .map_or("", |s| s.name.as_str())
    }

    pub(crate) fn saved_name(&self, id: &str) -> &str {
        self.workspaces
            .workspaces
            .get(id)
            .map_or("", |w| w.name.as_str())
    }

    /// Id salinan tersimpan workspace terbuka `id`, bila masih ada di file.
    pub(crate) fn saved_copy(&self, id: SpaceId) -> Option<String> {
        self.spaces
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.saved.clone())
            .filter(|w| self.workspaces.workspaces.contains_key(w))
    }

    pub(crate) fn open_workspaces(&mut self) {
        self.modal = Some(Modal::Workspaces(WsPanel {
            selected: self.space_index(),
            form: None,
            renaming: None,
            confirm: None,
        }));
    }

    /// Tab workspace `space` sebagai daftar tab tersimpan (kosong bila tidak
    /// ada).
    fn capture_tabs(&self, space: SpaceId) -> Vec<WsTab> {
        let mut out = Vec::new();
        for tab in self.tabs.iter().filter(|t| t.space == space) {
            let keep: Vec<&Pane> = tab.panes.iter().filter(|p| savable(p)).collect();
            if keep.is_empty() {
                continue;
            }
            let mut layout = Some(tab.layout.clone());
            for p in tab.panes.iter().filter(|p| !savable(p)) {
                layout = layout.and_then(|l| l.remove(p.id));
            }
            let index: HashMap<PaneId, usize> =
                keep.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
            let Some(layout) = layout.and_then(|l| to_layout(&l, &index)) else {
                continue;
            };
            out.push(WsTab {
                layout: layout.to_string(),
                panes: keep
                    .iter()
                    .map(|p| {
                        // Folder panel SFTP: dari pane hidup, atau dari pane
                        // yang sedang menyambung ulang.
                        let dirs = match &p.state {
                            PaneState::Sftp(v) => {
                                Some([v.panels[0].cwd.clone(), v.panels[1].cwd.clone()])
                            }
                            PaneState::Lost(l) => match &l.resume {
                                Resume::Sftp(paths) => Some(paths.clone()),
                                _ => None,
                            },
                            _ => p.sftp_start.clone(),
                        }
                        .filter(|_| p.kind == PaneKind::Sftp);
                        let [local, remote] = dirs.map_or([None, None], |[l, r]| {
                            [
                                Some(l).filter(|s| !s.is_empty()),
                                Some(r).filter(|s| !s.is_empty()),
                            ]
                        });
                        WsPane {
                            host: p.source.id().to_string(),
                            sftp: p.kind == PaneKind::Sftp,
                            cwd: (p.kind == PaneKind::Terminal)
                                .then(|| p.cwd.clone())
                                .flatten(),
                            local,
                            remote,
                        }
                    })
                    .collect(),
            });
        }
        out
    }

    /// Workspace hidup yang berasal dari workspace tersimpan `id`.
    fn space_saved_as(&mut self, id: &str) -> Option<&mut crate::spaces::Space> {
        self.spaces
            .iter_mut()
            .find(|s| s.saved.as_deref() == Some(id))
    }

    fn save_workspaces(&mut self, file: shelm_core::WorkspacesFile, msg: String) -> bool {
        match file.save(&self.paths.workspaces_file()) {
            Ok(()) => {
                self.workspaces = file;
                self.flash(msg, false);
                true
            }
            Err(e) => {
                self.flash(format!("Failed to save: {e:#}"), true);
                false
            }
        }
    }

    pub(crate) fn workspaces_key(&mut self, k: KeyEvent) {
        let rows = self.workspace_rows();
        let Some(Modal::Workspaces(p)) = &mut self.modal else {
            return;
        };
        if let Some(form) = &mut p.form {
            match form.handle_key(&k) {
                FormAction::Submit => self.rename_workspace(),
                FormAction::Cancel => p.form = None,
                FormAction::None => {}
            }
            return;
        }
        if let Some(c) = p.confirm.take() {
            if matches!(k.code, KeyCode::Char('y') | KeyCode::Enter) {
                match c {
                    WsConfirm::Delete(id) => self.delete_saved(&id),
                    WsConfirm::Overwrite(id) => self.save_space(id),
                    WsConfirm::Close(id) => self.close_listed(id),
                }
            }
            return;
        }
        p.selected = p.selected.min(rows.len().saturating_sub(1));
        let Some(row) = rows.get(p.selected).cloned() else {
            return;
        };
        match (k.code, row) {
            (KeyCode::Esc | KeyCode::Char('q'), _) => self.modal = None,
            (KeyCode::Char('j') | KeyCode::Down, _) => {
                p.selected = (p.selected + 1).min(rows.len() - 1)
            }
            (KeyCode::Char('k') | KeyCode::Up, _) => p.selected = p.selected.saturating_sub(1),
            (KeyCode::Char('n'), _) => self.open_new_space(),
            (KeyCode::Char('e'), row) => {
                let name = match &row {
                    WsRow::Live(id) => self.space_name(*id),
                    WsRow::Saved(id) => self.saved_name(id),
                }
                .to_string();
                if let Some(Modal::Workspaces(p)) = &mut self.modal {
                    p.form = Some(Form::workspace_name(&name));
                    p.renaming = Some(row);
                }
            }
            (KeyCode::Char('s'), WsRow::Live(id)) => {
                if self.capture_tabs(id).is_empty() {
                    return self.flash(NOTHING_TO_SAVE, true);
                }
                if self.saved_copy(id).is_some() {
                    self.ask_workspace(WsConfirm::Overwrite(id));
                } else {
                    self.save_space(id);
                }
            }
            (KeyCode::Char('x'), WsRow::Live(id)) => {
                if self.space_sessions(id) > 0 {
                    self.ask_workspace(WsConfirm::Close(id));
                } else {
                    self.close_listed(id);
                }
            }
            (KeyCode::Char('d') | KeyCode::Delete, WsRow::Saved(id)) => {
                self.ask_workspace(WsConfirm::Delete(id));
            }
            (KeyCode::Char('d') | KeyCode::Delete, WsRow::Live(id)) => match self.saved_copy(id) {
                Some(saved) => self.ask_workspace(WsConfirm::Delete(saved)),
                None => self.flash(
                    format!("Workspace \"{}\" has no saved copy", self.space_name(id)),
                    true,
                ),
            },
            (KeyCode::Enter, WsRow::Live(id)) => {
                self.modal = None;
                self.enter_space(id);
            }
            (KeyCode::Enter, WsRow::Saved(id)) => self.open_workspace(&id),
            _ => {}
        }
    }

    fn ask_workspace(&mut self, c: WsConfirm) {
        if let Some(Modal::Workspaces(p)) = &mut self.modal {
            p.confirm = Some(c);
        }
    }

    /// Tampilkan workspace `id`; bila sudah aktif tetapi daftar host yang
    /// terlihat, kembali ke tabnya.
    pub(crate) fn enter_space(&mut self, id: SpaceId) {
        self.switch_space(id);
        if self.view == View::Hosts && self.last_tab < self.tabs.len() {
            self.show_tab(self.last_tab);
        }
    }

    fn close_listed(&mut self, id: SpaceId) {
        let name = self.space_name(id).to_string();
        self.close_space(id);
        self.flash(format!("Workspace \"{name}\" closed"), false);
    }

    fn delete_saved(&mut self, id: &str) {
        let mut file = self.workspaces.clone();
        let Some(w) = file.workspaces.remove(id) else {
            return;
        };
        let open = self.space_saved_as(id).is_some();
        let msg = if open {
            let kept = self
                .space_saved_as(id)
                .map(|s| s.id)
                .is_some_and(|s| !self.tabs_of(s).is_empty());
            let note = if kept { " · tabs stay open" } else { "" };
            format!("Saved copy of \"{}\" deleted{note}", w.name)
        } else {
            format!("Workspace \"{}\" deleted", w.name)
        };
        if self.save_workspaces(file, msg)
            && let Some(s) = self.space_saved_as(id)
        {
            s.saved = None;
        }
    }

    /// Simpan tab workspace `id`: timpa salinannya, atau buat yang baru.
    fn save_space(&mut self, id: SpaceId) {
        let tabs = self.capture_tabs(id);
        if tabs.is_empty() {
            return self.flash(NOTHING_TO_SAVE, true);
        }
        let name = self.space_name(id).to_string();
        let count = crate::plural(tabs.len(), "tab", "");
        let mut file = self.workspaces.clone();
        let old = self.saved_copy(id);
        let verb = if old.is_some() { "updated" } else { "saved" };
        let saved = old.unwrap_or_else(|| file.new_id(&name));
        file.workspaces.insert(
            saved.clone(),
            Workspace {
                name: name.clone(),
                tabs,
            },
        );
        if self.save_workspaces(file, format!("Workspace \"{name}\" {verb} ({count})"))
            && let Some(s) = self.spaces.iter_mut().find(|s| s.id == id)
        {
            s.saved = Some(saved);
        }
    }

    /// Ganti nama workspace beserta salinan tersimpannya.
    fn rename_workspace(&mut self) {
        let Some(Modal::Workspaces(p)) = &mut self.modal else {
            return;
        };
        let (Some(form), Some(row)) = (&mut p.form, p.renaming.clone()) else {
            return;
        };
        let Some(name) = form.value(0) else {
            form.error = Some("Name is required".into());
            return;
        };
        let msg = format!("Workspace renamed to \"{name}\"");
        let saved = match &row {
            WsRow::Live(id) => self.saved_copy(*id),
            WsRow::Saved(id) => Some(id.clone()),
        };
        if let Some(w) = saved {
            let mut file = self.workspaces.clone();
            if let Some(w) = file.workspaces.get_mut(&w) {
                w.name = name.clone();
            }
            if !self.save_workspaces(file, msg) {
                return;
            }
        } else {
            self.flash(msg, false);
        }
        if let WsRow::Live(id) = row
            && let Some(s) = self.spaces.iter_mut().find(|s| s.id == id)
        {
            s.name = name;
        }
        // Urutan bisa berubah: pilihan mengikuti barisnya.
        let pos = self.workspace_rows().iter().position(|r| *r == row);
        if let Some(Modal::Workspaces(p)) = &mut self.modal {
            p.form = None;
            p.renaming = None;
            p.selected = pos.unwrap_or(0);
        }
    }

    /// Buka workspace tersimpan sebagai workspace hidup.
    pub(crate) fn open_workspace(&mut self, id: &str) {
        let Some(ws) = self.workspaces.workspaces.get(id).cloned() else {
            return;
        };
        // Sudah terbuka: pindah ke sana, bukan menggandakannya.
        if let Some(open) = self
            .spaces
            .iter()
            .find(|s| s.saved.as_deref() == Some(id))
            .map(|s| s.id)
        {
            self.modal = None;
            self.enter_space(open);
            return;
        }
        let now = Instant::now();
        let mut opened: Vec<Tab> = Vec::new();
        let mut skipped = 0;
        let mut bad_layout = 0;
        // Pane yang langsung memakai koneksi yang sudah hidup.
        let mut on_conn: Vec<(PaneId, Arc<Connection>, shelm_core::HostTarget)> = Vec::new();
        for wt in &ws.tabs {
            let Ok(layout) = parse_layout(&wt.layout, wt.panes.len()) else {
                bad_layout += 1;
                continue;
            };
            let mut ids: Vec<Option<PaneId>> = Vec::new();
            let mut panes = Vec::new();
            for wp in &wt.panes {
                let Some(entry) = self
                    .list
                    .entries
                    .iter()
                    .find(|e| e.source.id() == wp.host)
                    .cloned()
                else {
                    skipped += 1;
                    ids.push(None);
                    continue;
                };
                let pid = self.new_pane_id();
                let kind = if wp.sftp {
                    PaneKind::Sftp
                } else {
                    PaneKind::Terminal
                };
                let mut pane = Pane::new(pid, &entry, kind);
                if let Some(cwd) = &wp.cwd {
                    pane.set_cwd(cwd.clone(), CwdSource::Restored);
                }
                if wp.sftp && (wp.local.is_some() || wp.remote.is_some()) {
                    // Kosong = folder bawaan panel (home).
                    pane.sftp_start = Some([
                        wp.local.clone().unwrap_or_default(),
                        wp.remote.clone().unwrap_or_default(),
                    ]);
                }
                match self.shared_conn(&entry.source) {
                    Some(conn) => on_conn.push((pid, conn, entry.target.clone())),
                    None => {
                        // Satu grup per host: semua pane host itu menunggu
                        // satu login.
                        let mut h = DefaultHasher::new();
                        wp.host.hash(&mut h);
                        pane.state = PaneState::Lost(Box::new(Lost::restored(
                            h.finish() as usize,
                            Resume::Terminal(None),
                            now,
                            "Opening workspace",
                        )));
                    }
                }
                ids.push(Some(pid));
                panes.push(pane);
            }
            // Layout dari indeks yang tidak dipakai tetap dibuka: pane yang
            // tidak ada di layout ditambahkan sebagai split.
            let Some(mut node) = to_node(&layout, &ids) else {
                continue;
            };
            let in_layout = node.panes();
            for pid in ids.iter().flatten().filter(|p| !in_layout.contains(p)) {
                node = Node::Split {
                    dir: SplitDir::Vertical,
                    ratio: 500,
                    a: Box::new(node),
                    b: Box::new(Node::Leaf(*pid)),
                };
            }
            let focus = node.panes()[0];
            let mut tab = Tab::new(panes.remove(0));
            tab.panes.extend(panes);
            tab.layout = node;
            tab.focus = focus;
            opened.push(tab);
        }
        self.modal = None;
        let mut why = String::new();
        if skipped > 0 {
            why.push_str(&format!(
                " · {} skipped: host was deleted",
                crate::plural(skipped, "pane", "")
            ));
        }
        if bad_layout > 0 {
            why.push_str(&format!(
                " · {} skipped: invalid layout",
                crate::plural(bad_layout, "tab", "")
            ));
        }
        if opened.is_empty() {
            let msg = if why.is_empty() {
                format!("Workspace \"{}\" is empty", ws.name)
            } else {
                format!("Workspace \"{}\" not opened{why}", ws.name)
            };
            return self.flash(msg, true);
        }
        let count = opened.len();
        self.add_space(&ws.name, Some(id.to_string()));
        let first = self.tabs.len();
        for tab in opened {
            self.add_tab(tab);
        }
        self.show_tab(first);
        self.relayout();
        for (pid, conn, target) in on_conn {
            self.start_on_conn(pid, conn, target);
        }
        let msg = format!(
            "Workspace \"{}\" opened ({}){why}",
            ws.name,
            crate::plural(count, "tab", "")
        );
        self.flash(msg, !why.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_conversion_roundtrip() {
        let node = Node::Split {
            dir: SplitDir::Vertical,
            ratio: 600,
            a: Box::new(Node::Leaf(10)),
            b: Box::new(Node::Split {
                dir: SplitDir::Horizontal,
                ratio: 500,
                a: Box::new(Node::Leaf(11)),
                b: Box::new(Node::Leaf(12)),
            }),
        };
        let index: HashMap<PaneId, usize> = [(10, 0), (11, 1), (12, 2)].into();
        let l = to_layout(&node, &index).unwrap();
        assert_eq!(l.to_string(), "v(0, h(1, 2))@60");
        let back = to_node(&l, &[Some(10), Some(11), Some(12)]).unwrap();
        assert_eq!(back, node);
    }

    #[test]
    fn missing_panes_collapse() {
        let l = parse_layout("v(0, h(1, 2))", 3).unwrap();
        // Pane 1 tidak dibuka: pasangannya (2) naik menggantikan split.
        let n = to_node(&l, &[Some(10), None, Some(12)]).unwrap();
        assert_eq!(n.panes(), [10, 12]);
        assert!(to_node(&l, &[None, None, None]).is_none());
    }
}
