//! Workspace hidup (M57): tab yang terbuka dikelompokkan per workspace, dan
//! tab bar hanya menampilkan tab workspace aktif.
//!
//! `App.tabs` tetap satu daftar dan [`View::Tab`] tetap indeks global; tiap
//! tab menyimpan id workspace-nya. `App.last_tab` selalu menunjuk tab di
//! workspace aktif, atau [`NO_TAB`] bila workspace itu belum punya tab.

use crate::app::{App, Modal, View};
use crate::form::Form;
use crate::layout::PaneId;
use crate::tabs::{PaneState, Tab};

pub type SpaceId = u64;

/// Nama workspace bawaan.
pub const MAIN: &str = "Main";
/// `last_tab` saat workspace aktif kosong.
pub const NO_TAB: usize = usize::MAX;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Space {
    pub id: SpaceId,
    pub name: String,
    /// Id di `workspaces.toml` bila dibuka dari (atau disimpan sebagai)
    /// workspace tersimpan.
    pub saved: Option<String>,
    /// Pane yang fokus saat workspace ini ditinggalkan.
    pub last_pane: Option<PaneId>,
}

impl Space {
    pub fn new(id: SpaceId, name: &str, saved: Option<String>) -> Self {
        Self {
            id,
            name: name.to_string(),
            saved,
            last_pane: None,
        }
    }

    pub fn main() -> Self {
        Self::new(0, MAIN, None)
    }
}

/// Ringkasan status workspace: yang paling butuh perhatian menang.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SpaceStatus {
    /// Belum punya tab.
    Empty,
    Live,
    /// Ada output baru di tab yang tidak dilihat.
    Activity,
    /// Menyambung atau menunggu sambung ulang.
    Connecting,
    /// Ada pane yang berakhir atau gagal.
    Ended,
}

fn pane_status(state: &PaneState) -> SpaceStatus {
    match state {
        PaneState::Ended { .. } => SpaceStatus::Ended,
        PaneState::Connecting | PaneState::Lost(_) => SpaceStatus::Connecting,
        PaneState::Live { .. } | PaneState::Sftp(_) | PaneState::Snippet(_) => SpaceStatus::Live,
    }
}

/// Indeks setelah elemen `removed` dibuang dari daftar.
fn shifted(i: usize, removed: usize) -> usize {
    if i != NO_TAB && i > removed { i - 1 } else { i }
}

impl App {
    /// Indeks global tab di workspace aktif, berurutan.
    pub(crate) fn space_tabs(&self) -> Vec<usize> {
        self.tabs_of(self.space)
    }

    pub(crate) fn tabs_of(&self, id: SpaceId) -> Vec<usize> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.space == id)
            .map(|(i, _)| i)
            .collect()
    }

    /// Tambahkan tab ke workspace aktif; mengembalikan indeks globalnya.
    pub(crate) fn add_tab(&mut self, mut tab: Tab) -> usize {
        tab.space = self.space;
        self.tabs.push(tab);
        self.tabs.len() - 1
    }

    /// Tampilkan tab `i` (indeks global), pindah workspace bila perlu.
    pub(crate) fn show_tab(&mut self, i: usize) {
        let Some(space) = self.tabs.get(i).map(|t| t.space) else {
            return;
        };
        if space != self.space {
            self.leave_space();
            self.space = space;
        }
        self.view = View::Tab(i);
        self.last_tab = i;
        self.tabs[i].activity = false;
        self.prune_spaces();
    }

    /// Tab ke-`n` (1-based) di workspace aktif.
    pub(crate) fn goto_tab(&mut self, n: usize) {
        if let Some(i) = n
            .checked_sub(1)
            .and_then(|n| self.space_tabs().get(n).copied())
        {
            self.show_tab(i);
        }
    }

    /// Putar antar [Hosts, tab1, tab2, …] di workspace aktif.
    pub(crate) fn cycle(&mut self, delta: i32) {
        let tabs = self.space_tabs();
        let cur = match self.view {
            View::Hosts => 0,
            View::Tab(i) => tabs.iter().position(|t| *t == i).map_or(0, |p| p + 1),
        };
        let next = (cur as i32 + delta).rem_euclid(tabs.len() as i32 + 1);
        if next == 0 {
            self.view = View::Hosts;
        } else {
            self.show_tab(tabs[next as usize - 1]);
        }
    }

    /// Ingat pane terakhir workspace aktif sebelum pindah.
    fn leave_space(&mut self) {
        let pane = self.tabs.get(self.last_tab).map(|t| t.focus);
        let id = self.space;
        if let Some(s) = self.spaces.iter_mut().find(|s| s.id == id) {
            s.last_pane = pane;
        }
        self.copy = None;
    }

    /// Workspace yang ditinggalkan tanpa tab dibuang.
    fn prune_spaces(&mut self) {
        let active = self.space;
        let tabs = &self.tabs;
        self.spaces
            .retain(|s| s.id == active || tabs.iter().any(|t| t.space == s.id));
    }

    /// Pindah ke workspace `id`: ke tab terakhirnya, atau daftar host bila
    /// belum punya tab.
    pub(crate) fn switch_space(&mut self, id: SpaceId) {
        let Some(last) = self.spaces.iter().find(|s| s.id == id).map(|s| s.last_pane) else {
            return;
        };
        if id == self.space {
            return;
        }
        let tab = last
            .and_then(|p| self.locate(p))
            .map(|(ti, _)| ti)
            .filter(|ti| self.tabs[*ti].space == id)
            .or_else(|| self.tabs_of(id).first().copied());
        match tab {
            Some(i) => self.show_tab(i),
            None => {
                self.leave_space();
                self.space = id;
                self.last_tab = NO_TAB;
                self.view = View::Hosts;
                self.prune_spaces();
            }
        }
    }

    pub(crate) fn cycle_space(&mut self, delta: i32) {
        if self.spaces.len() < 2 {
            return self.flash("Only one workspace is open", true);
        }
        let next = (self.space_index() as i32 + delta).rem_euclid(self.spaces.len() as i32);
        self.switch_space(self.spaces[next as usize].id);
    }

    pub(crate) fn space_status(&self, id: SpaceId) -> SpaceStatus {
        self.tabs
            .iter()
            .filter(|t| t.space == id)
            .flat_map(|t| {
                let seen = if t.activity {
                    SpaceStatus::Activity
                } else {
                    SpaceStatus::Empty
                };
                t.panes.iter().map(|p| pane_status(&p.state)).chain([seen])
            })
            .max()
            .unwrap_or(SpaceStatus::Empty)
    }

    /// Pane workspace `id` yang belum berakhir.
    pub(crate) fn space_sessions(&self, id: SpaceId) -> usize {
        self.tabs
            .iter()
            .filter(|t| t.space == id)
            .flat_map(|t| &t.panes)
            .filter(|p| !matches!(p.state, PaneState::Ended { .. }))
            .count()
    }

    /// Tutup workspace beserta semua tabnya. Bila yang aktif, pindah ke
    /// workspace lain; bila satu-satunya, mulai lagi dengan `Main` kosong.
    pub(crate) fn close_space(&mut self, id: SpaceId) {
        if id == self.space {
            let at = self.space_index();
            let other = self.spaces.get(at + 1).or(self.spaces[..at].last());
            match other.map(|s| s.id) {
                Some(o) => self.switch_space(o),
                None => {
                    self.add_space(MAIN, None);
                }
            }
        }
        for ti in self.tabs_of(id).into_iter().rev() {
            self.close_tab(ti);
        }
        self.spaces.retain(|s| s.id != id);
    }

    /// Posisi workspace aktif di daftar.
    pub(crate) fn space_index(&self) -> usize {
        self.spaces
            .iter()
            .position(|s| s.id == self.space)
            .unwrap_or(0)
    }

    /// Buat workspace kosong dan jadikan aktif.
    pub(crate) fn add_space(&mut self, name: &str, saved: Option<String>) -> SpaceId {
        let id = self.spaces.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        self.spaces.push(Space::new(id, name, saved));
        self.switch_space(id);
        id
    }

    pub(crate) fn open_new_space(&mut self) {
        let name = (2..)
            .map(|n| format!("Workspace {n}"))
            .find(|n| self.spaces.iter().all(|s| s.name != *n))
            .unwrap_or_default();
        self.modal = Some(Modal::Form(Form::new_space(&name)));
    }

    pub(crate) fn submit_new_space(&mut self) {
        let Some(Modal::Form(form)) = &mut self.modal else {
            return;
        };
        let Some(name) = form.value(0) else {
            form.error = Some("Name is required".into());
            return;
        };
        self.modal = None;
        self.add_space(&name, None);
        self.flash(
            format!("Workspace \"{name}\" created · connect to a host to add a tab"),
            false,
        );
    }

    /// Tutup tab `ti` (indeks global). Bila itu tab yang sedang dilihat,
    /// pindah ke tetangganya di workspace yang sama, atau ke daftar host.
    pub(crate) fn close_tab(&mut self, ti: usize) {
        let Some(space) = self.tabs.get(ti).map(|t| t.space) else {
            return;
        };
        let pos = self.tabs_of(space).iter().position(|i| *i == ti);
        self.drop_tab(ti);
        let left = self.tabs_of(space);
        let neighbor = pos.and_then(|p| left.get(p).or(left.last())).copied();
        if self.view == View::Tab(ti) {
            self.view = neighbor.map_or(View::Hosts, View::Tab);
        } else if let View::Tab(i) = self.view {
            self.view = View::Tab(shifted(i, ti));
        }
        self.last_tab = if self.last_tab == ti {
            neighbor.unwrap_or(NO_TAB)
        } else {
            shifted(self.last_tab, ti)
        };
        self.prune_spaces();
    }
}
