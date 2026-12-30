//! Menu klik kanan (M55) di kartu host, tab, dan baris SFTP.
//!
//! Isinya hanya aksi yang sudah ada. Target disimpan sebagai identitas (host,
//! id pane, nama file), bukan nomor baris, sehingga daftar yang berubah saat
//! menu terbuka tidak membuat aksi mengenai target lain.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;

use crate::actions::{Action, Scope};
use crate::app::{App, Modal};
use crate::hostlist::Source;
use crate::layout::PaneId;
use crate::session_log::is_logging;
use crate::sftp_ui::MenuTarget;
use crate::tabs::{PaneKind, PaneState};
use crate::ws_ui::WsRow;

/// Lebar maksimum judul (nama target).
const TITLE_W: usize = 28;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Act {
    Host(Source, Action),
    /// Aksi pada tab yang memuat pane ini.
    Tab(PaneId, Action),
    /// Tombol dialog workspace pada baris ini (M59).
    Space(WsRow, KeyCode),
    /// Tombol SFTP pada baris bernama `name` (`None` = `..`) di panel `side`.
    Sftp {
        pane: PaneId,
        side: usize,
        name: Option<String>,
        key: char,
    },
}

pub struct Item {
    pub label: String,
    pub key: String,
    act: Act,
}

pub struct Menu {
    pub title: String,
    pub items: Vec<Item>,
    pub selected: usize,
    /// Posisi kursor saat menu dibuka.
    at: (u16, u16),
}

impl Menu {
    /// Kotak menu di dekat kursor, digeser agar muat di layar.
    pub fn rect(&self, screen: Rect) -> Rect {
        let row = |i: &Item| i.label.chars().count() + i.key.chars().count() + 3;
        let w = self.items.iter().map(row).max().unwrap_or(0);
        let w = w.max(self.title.chars().count() + 2) as u16 + 4;
        place(self.at, w, self.items.len() as u16 + 2, screen)
    }
}

/// Sudut kiri atas di `at`; dibalik ke atas kursor bila bawahnya tidak cukup.
fn place((x, y): (u16, u16), w: u16, h: u16, screen: Rect) -> Rect {
    let (w, h) = (w.min(screen.width), h.min(screen.height));
    let x = x.min(screen.right() - w).max(screen.x);
    let y = if y + h <= screen.bottom() {
        y
    } else {
        (y + 1).saturating_sub(h)
    };
    Rect::new(x, y.clamp(screen.y, screen.bottom() - h), w, h)
}

impl App {
    fn open_menu(&mut self, title: &str, items: Vec<Item>, at: (u16, u16)) {
        if items.is_empty() {
            return;
        }
        self.prefix.disarm();
        self.copy = None;
        self.modal = Some(Modal::Menu(Menu {
            title: crate::ui::hosts::ellipsize(title, TITLE_W),
            items,
            selected: 0,
            at,
        }));
    }

    /// Menu untuk host yang sedang dipilih.
    pub(crate) fn open_host_menu(&mut self, at: (u16, u16)) {
        let Some(e) = self.list.selected_entry() else {
            return;
        };
        let (src, name) = (e.source.clone(), e.host.name.clone());
        let km = self.prefix.keymap();
        let item = |label: &str, a: Action| Item {
            label: label.into(),
            key: km.label(Scope::Hosts, a).unwrap_or_default(),
            act: Act::Host(src.clone(), a),
        };
        let mut items = vec![item("Connect in new tab", Action::Connect)];
        if self.last_tab < self.tabs.len() {
            items.push(item("Connect in split", Action::ConnectSplit));
        }
        items.extend([
            item("SFTP in new tab", Action::SftpTab),
            item("Edit", Action::EditHost),
            item("Delete", Action::DeleteHost),
        ]);
        self.open_menu(&name, items, at);
    }

    /// Menu workspace di panel samping. Aksinya memakai dialog `^a W`,
    /// termasuk konfirmasi dan form ganti namanya.
    pub(crate) fn open_space_menu(&mut self, row: WsRow, at: (u16, u16)) {
        let c = KeyCode::Char;
        let (name, items) = match &row {
            WsRow::Live(id) => {
                let mut v = Vec::new();
                if *id != self.space {
                    v.push(("Switch to workspace", KeyCode::Enter));
                }
                v.extend([
                    ("Save", c('s')),
                    ("Rename", c('e')),
                    ("Close workspace", c('x')),
                ]);
                if self.saved_copy(*id).is_some() {
                    v.push(("Delete saved copy", c('d')));
                }
                (self.space_name(*id), v)
            }
            WsRow::Saved(id) => (
                self.saved_name(id),
                vec![
                    ("Open", KeyCode::Enter),
                    ("Rename", c('e')),
                    ("Delete", c('d')),
                ],
            ),
        };
        let name = name.to_string();
        let items = items
            .into_iter()
            .map(|(label, code)| Item {
                label: label.into(),
                key: String::new(),
                act: Act::Space(row.clone(), code),
            })
            .collect();
        self.open_menu(&name, items, at);
    }

    /// Pindah ke tab `i`, lalu buka menunya. Split, zoom, dan log berlaku
    /// untuk pane yang fokus di tab itu.
    pub(crate) fn open_tab_menu(&mut self, i: usize, at: (u16, u16)) {
        self.show_tab(i);
        let Some(tab) = self.tabs.get(i) else { return };
        let Some(p) = tab.focused() else { return };
        let (id, name) = (p.id, tab.name());
        let km = self.prefix.keymap();
        let item = |label: &str, a: Action| Item {
            label: label.into(),
            key: km.label(Scope::Session, a).unwrap_or_default(),
            act: Act::Tab(id, a),
        };
        let mut items = Vec::new();
        if p.kind != PaneKind::Snippet {
            items.push(item("Split left-right", Action::SplitVertical));
            items.push(item("Split top-bottom", Action::SplitHorizontal));
        }
        if tab.panes.len() > 1 {
            let label = if tab.zoom { "Unzoom pane" } else { "Zoom pane" };
            items.push(item(label, Action::Zoom));
        }
        if p.kind == PaneKind::Terminal && matches!(p.state, PaneState::Live { .. }) {
            let label = if is_logging(&p.log) {
                "Stop session log"
            } else {
                "Start session log"
            };
            items.push(item(label, Action::ToggleLog));
        }
        items.push(item("Close tab", Action::CloseTab));
        self.open_menu(&name, items, at);
    }

    /// Klik kanan di pane SFTP: pilih barisnya, lalu buka menu.
    pub(crate) fn open_sftp_menu(&mut self, pane: PaneId, at: (u16, u16)) {
        self.focus_pane(pane);
        let Some(t) = self.sftp_menu_target(pane, at.0, at.1) else {
            return;
        };
        let MenuTarget {
            side,
            name,
            is_dir,
            marked,
        } = t;
        let item = |label: String, key: char, shown: &str| Item {
            label,
            key: shown.into(),
            act: Act::Sftp {
                pane,
                side,
                name: name.clone(),
                key,
            },
        };
        let mut items = Vec::new();
        if is_dir {
            items.push(item("Open".into(), '\n', "Enter"));
        } else {
            items.push(item("View".into(), 'v', "v"));
            items.push(item("Edit".into(), 'e', "e"));
        }
        if name.is_some() {
            items.push(item("Rename".into(), 'r', "r"));
        }
        if marked > 0 {
            // Berlaku untuk semua yang ditandai, bukan baris yang diklik;
            // labelnya harus menyebut itu.
            let many = crate::plural(marked, "marked item", "");
            items.push(item(format!("Copy {many}"), 'c', "c"));
            items.push(item(format!("Chmod {many}"), 'p', "p"));
            items.push(item(format!("Chown {many}"), 'o', "o"));
            items.push(item(format!("Delete {many}"), 'D', "D"));
        } else if name.is_some() {
            items.push(item("Copy to other panel".into(), 'c', "c"));
            items.push(item("Change permissions (chmod)".into(), 'p', "p"));
            items.push(item("Change owner (chown)".into(), 'o', "o"));
            items.push(item("Delete".into(), 'D', "D"));
        }
        let title = name.clone().unwrap_or_else(|| "..".into());
        self.open_menu(&title, items, at);
    }

    pub(crate) fn menu_key(&mut self, k: KeyEvent) {
        let Some(Modal::Menu(m)) = &mut self.modal else {
            return;
        };
        let n = m.items.len();
        match k.code {
            KeyCode::Down | KeyCode::Char('j') => m.selected = (m.selected + 1).min(n - 1),
            KeyCode::Up | KeyCode::Char('k') => m.selected = m.selected.saturating_sub(1),
            KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
            KeyCode::Enter => {
                let act = m.items[m.selected.min(n - 1)].act.clone();
                let title = m.title.clone();
                self.modal = None;
                self.run_menu(act, &title);
            }
            _ => {}
        }
    }

    fn run_menu(&mut self, act: Act, title: &str) {
        match act {
            Act::Host(src, action) => {
                self.list.select_source(&src);
                if self.list.selected_entry().is_some_and(|e| e.source == src) {
                    self.run_action(action);
                } else {
                    self.flash(format!("Host \"{title}\" no longer exists"), true);
                }
            }
            Act::Space(row, code) => {
                // Workspace bisa sudah hilang selagi menu terbuka.
                let Some(i) = self.workspace_rows().iter().position(|r| *r == row) else {
                    return;
                };
                self.open_workspaces();
                if let Some(Modal::Workspaces(p)) = &mut self.modal {
                    p.selected = i;
                }
                self.workspaces_key(KeyEvent::from(code));
                // Dialognya hanya perlu tampil bila menunggu jawaban.
                if let Some(Modal::Workspaces(p)) = &self.modal
                    && p.form.is_none()
                    && p.confirm.is_none()
                {
                    self.modal = None;
                }
            }
            Act::Tab(id, action) => {
                // Tab bisa sudah tertutup sendiri; tidak ada yang perlu dilakukan.
                let Some((ti, _)) = self.locate(id) else {
                    return;
                };
                self.show_tab(ti);
                self.focus_pane(id);
                self.run_action(action);
            }
            Act::Sftp {
                pane,
                side,
                name,
                key,
            } => {
                let Some((ti, _)) = self.locate(pane) else {
                    return;
                };
                self.show_tab(ti);
                self.focus_pane(pane);
                if !self.sftp_select(pane, side, name.as_deref()) {
                    self.flash(format!("\"{title}\" is no longer in this directory"), true);
                    return;
                }
                let code = match key {
                    '\n' => KeyCode::Enter,
                    c => KeyCode::Char(c),
                };
                self.sftp_key(pane, KeyEvent::from(code));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_stays_on_screen() {
        let s = Rect::new(0, 0, 80, 24);
        assert_eq!(place((10, 5), 20, 6, s), Rect::new(10, 5, 20, 6));
        // Tepi kanan: digeser. Tepi bawah: dibuka ke atas kursor.
        assert_eq!(place((75, 5), 20, 6, s), Rect::new(60, 5, 20, 6));
        assert_eq!(place((10, 22), 20, 6, s), Rect::new(10, 17, 20, 6));
        // Layar lebih kecil dari menu.
        let tiny = Rect::new(0, 0, 12, 4);
        assert_eq!(place((11, 3), 20, 6, tiny), Rect::new(0, 0, 12, 4));
    }
}
