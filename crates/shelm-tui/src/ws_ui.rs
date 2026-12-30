//! Panel workspace (M21): simpan tab yang terbuka sebagai susunan bernama,
//! lalu buka lagi sebagai tab baru. Host yang sudah tersambung memakai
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
use crate::form::{Form, FormAction, FormMode};
use crate::layout::{Node, PaneId, SplitDir};
use crate::reconnect::{Lost, Resume};
use crate::tabs::{CwdSource, Pane, PaneKind, PaneState, Tab};

const NOTHING_TO_SAVE: &str =
    "Nothing to save in this workspace: open a terminal or SFTP tab first";

pub enum WsConfirm {
    Delete(String),
    /// Timpa workspace dengan tab yang sedang terbuka.
    Overwrite(String),
}

pub struct WsPanel {
    pub selected: usize,
    pub form: Option<Form>,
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
    pub(crate) fn workspace_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.workspaces.workspaces.keys().cloned().collect();
        ids.sort_by_key(|id| self.workspaces.workspaces[id].name.to_lowercase());
        ids
    }

    pub(crate) fn open_workspaces(&mut self) {
        self.modal = Some(Modal::Workspaces(WsPanel {
            selected: 0,
            form: None,
            confirm: None,
        }));
    }

    /// Tab di workspace aktif sebagai daftar tab tersimpan (kosong bila
    /// tidak ada).
    fn capture_tabs(&self) -> Vec<WsTab> {
        let mut out = Vec::new();
        for tab in self.tabs.iter().filter(|t| t.space == self.space) {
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
        let ids = self.workspace_ids();
        let Some(Modal::Workspaces(p)) = &mut self.modal else {
            return;
        };
        if let Some(form) = &mut p.form {
            match form.handle_key(&k) {
                FormAction::Submit => self.submit_workspace_form(),
                FormAction::Cancel => p.form = None,
                FormAction::None => {}
            }
            return;
        }
        if let Some(c) = p.confirm.take() {
            if matches!(k.code, KeyCode::Char('y') | KeyCode::Enter) {
                match c {
                    WsConfirm::Delete(id) => {
                        let mut file = self.workspaces.clone();
                        let saved = id.clone();
                        let name = file.workspaces.remove(&id).map(|w| w.name).unwrap_or(id);
                        if self.save_workspaces(file, format!("Workspace \"{name}\" deleted"))
                            && let Some(s) = self.space_saved_as(&saved)
                        {
                            s.saved = None;
                        }
                    }
                    WsConfirm::Overwrite(id) => {
                        let tabs = self.capture_tabs();
                        let mut file = self.workspaces.clone();
                        if let Some(w) = file.workspaces.get_mut(&id) {
                            let n = tabs.len();
                            w.tabs = tabs;
                            let name = w.name.clone();
                            self.save_workspaces(
                                file,
                                format!(
                                    "Workspace \"{name}\" updated ({})",
                                    crate::plural(n, "tab", "")
                                ),
                            );
                        }
                    }
                }
            }
            return;
        }
        let len = ids.len();
        let sel = ids.get(p.selected).cloned();
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
            KeyCode::Char('j') | KeyCode::Down if len > 0 => {
                p.selected = (p.selected + 1).min(len - 1)
            }
            KeyCode::Char('k') | KeyCode::Up => p.selected = p.selected.saturating_sub(1),
            KeyCode::Char('n') => {
                if self.capture_tabs().is_empty() {
                    return self.flash(NOTHING_TO_SAVE, true);
                }
                if let Some(Modal::Workspaces(p)) = &mut self.modal {
                    p.form = Some(Form::workspace_name("", FormMode::New));
                }
            }
            KeyCode::Char('e') => {
                if let Some(id) = sel {
                    let name = self.workspaces.workspaces[&id].name.clone();
                    if let Some(Modal::Workspaces(p)) = &mut self.modal {
                        p.form = Some(Form::workspace_name(&name, FormMode::Edit(id)));
                    }
                }
            }
            KeyCode::Char('s') => {
                if self.capture_tabs().is_empty() {
                    return self.flash(NOTHING_TO_SAVE, true);
                }
                if let (Some(id), Some(Modal::Workspaces(p))) = (sel, &mut self.modal) {
                    p.confirm = Some(WsConfirm::Overwrite(id));
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                p.confirm = sel.map(WsConfirm::Delete);
            }
            KeyCode::Enter => {
                if let Some(id) = sel {
                    self.open_workspace(&id);
                }
            }
            _ => {}
        }
    }

    fn submit_workspace_form(&mut self) {
        let Some(Modal::Workspaces(p)) = &mut self.modal else {
            return;
        };
        let Some(form) = &mut p.form else { return };
        let Some(name) = form.value(0) else {
            form.error = Some("Name is required".into());
            return;
        };
        let mode = form.mode.clone();
        let new = mode == FormMode::New;
        let mut file = self.workspaces.clone();
        let (id, msg) = match mode {
            FormMode::Edit(id) => {
                if let Some(w) = file.workspaces.get_mut(&id) {
                    w.name = name.clone();
                }
                if let Some(s) = self.space_saved_as(&id) {
                    s.name = name.clone();
                }
                (id, format!("Workspace renamed to \"{name}\""))
            }
            FormMode::New => {
                let id = file.new_id(&name);
                let tabs = self.capture_tabs();
                let n = tabs.len();
                file.workspaces.insert(
                    id.clone(),
                    Workspace {
                        name: name.clone(),
                        tabs,
                    },
                );
                (
                    id,
                    format!(
                        "Workspace \"{name}\" saved ({})",
                        crate::plural(n, "tab", "")
                    ),
                )
            }
        };
        if self.save_workspaces(file, msg) {
            // Workspace aktif kini punya nama dan salinan tersimpan itu.
            if new {
                let active = self.space_index();
                self.spaces[active].name = name;
                self.spaces[active].saved = Some(id.clone());
            }
            let pos = self.workspace_ids().iter().position(|i| *i == id);
            if let Some(Modal::Workspaces(p)) = &mut self.modal {
                p.form = None;
                p.selected = pos.unwrap_or(0);
            }
        }
    }

    /// Buka workspace sebagai tab baru.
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
            self.switch_space(open);
            if self.view == View::Hosts && self.last_tab < self.tabs.len() {
                self.show_tab(self.last_tab);
            }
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
