//! Dialog kelola grup, identitas, dan keychain.

use crossterm::event::{KeyCode, KeyEvent};
use shelm_core::{Group, Identity};

use crate::app::{App, Modal};
use crate::form::{Form, FormAction, FormKind, FormMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManageKind {
    Groups,
    Identities,
    Keys,
}

pub struct Manager {
    pub kind: ManageKind,
    pub selected: usize,
    pub form: Option<Form>,
    /// Id yang menunggu konfirmasi hapus.
    pub confirm: Option<String>,
    pub error: Option<String>,
    /// Impor key berpassphrase yang menunggu passphrase.
    pub passphrase: Option<crate::keychain::PendingImport>,
}

/// Satu baris di daftar: (id, judul, keterangan).
/// Kata benda untuk flash, mis. `Group "Prod" saved` (M52).
fn kind_noun(kind: ManageKind) -> &'static str {
    match kind {
        ManageKind::Groups => "Group",
        ManageKind::Identities => "Identity",
        ManageKind::Keys => "Key",
    }
}

pub struct Item {
    pub id: String,
    pub title: String,
    pub detail: String,
}

impl Manager {
    pub fn new(kind: ManageKind) -> Self {
        Self {
            kind,
            selected: 0,
            form: None,
            confirm: None,
            error: None,
            passphrase: None,
        }
    }
}

impl App {
    pub(crate) fn open_manager(&mut self, kind: ManageKind) {
        self.modal = Some(Modal::Manager(Manager::new(kind)));
    }

    pub(crate) fn manager_items(&self, kind: ManageKind) -> Vec<Item> {
        let mut items: Vec<Item> = match kind {
            ManageKind::Groups => self
                .file
                .groups
                .iter()
                .map(|(id, g)| {
                    let (hosts, subs) = self.file.group_usage(id);
                    let mut d = vec![crate::plural(hosts, "host", "")];
                    if subs > 0 {
                        d.push(crate::plural(subs, "subgroup", ""));
                    }
                    if let Some(p) = &g.parent {
                        d.push(format!("parent: {}", self.file.group_name(p)));
                    }
                    if let Some(u) = &g.user {
                        d.push(format!("user {u}"));
                    }
                    if let Some(i) = &g.identity {
                        d.push(format!("identity {}", self.ids.display(i)));
                    }
                    Item {
                        id: id.clone(),
                        title: self.file.group_name(id).to_string(),
                        detail: d.join(" · "),
                    }
                })
                .collect(),
            ManageKind::Identities => self
                .ids
                .identities
                .iter()
                .map(|(id, i)| {
                    let mut d = vec![format!("user {}", i.user.as_deref().unwrap_or("—"))];
                    if let Some(k) = &i.key {
                        d.push(format!("key {k}"));
                    }
                    if self.vault.contains(&format!("identity/{id}/password")) {
                        d.push("password in vault".into());
                    }
                    d.push(format!("used by {}", self.file.identity_usage(id)));
                    Item {
                        id: id.clone(),
                        title: self.ids.display(id).to_string(),
                        detail: d.join(" · "),
                    }
                })
                .collect(),
            ManageKind::Keys => self.keychain_items(),
        };
        items.sort_by_key(|i| i.title.to_lowercase());
        items
    }

    pub(crate) fn manager_key(&mut self, k: KeyEvent) {
        let Some(Modal::Manager(m)) = &mut self.modal else {
            return;
        };
        if m.kind == ManageKind::Keys {
            self.keychain_key(k);
            return;
        }
        // Form terbuka di atas daftar.
        if let Some(form) = &mut m.form {
            match form.handle_key(&k) {
                FormAction::Submit => self.manager_save(),
                FormAction::Cancel => m.form = None,
                FormAction::None => {}
            }
            return;
        }
        let kind = m.kind;
        if let Some(id) = m.confirm.clone() {
            match k.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    m.confirm = None;
                    self.manager_delete(kind, &id);
                }
                _ => m.confirm = None,
            }
            return;
        }
        let items = self.manager_items(kind);
        let Some(Modal::Manager(m)) = &mut self.modal else {
            return;
        };
        m.error = None;
        let len = items.len();
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
            KeyCode::Tab => {
                let next = match kind {
                    ManageKind::Groups => ManageKind::Identities,
                    ManageKind::Identities => ManageKind::Keys,
                    ManageKind::Keys => ManageKind::Groups,
                };
                *m = Manager::new(next);
            }
            KeyCode::Char('j') | KeyCode::Down if len > 0 => {
                m.selected = (m.selected + 1).min(len - 1)
            }
            KeyCode::Char('k') | KeyCode::Up => m.selected = m.selected.saturating_sub(1),
            KeyCode::Char('n') => {
                m.form = Some(match kind {
                    ManageKind::Groups => {
                        Form::group(&Group::default(), &self.file, &self.ids, FormMode::New)
                    }
                    ManageKind::Identities => Form::identity(&Identity::default(), FormMode::New),
                    ManageKind::Keys => return,
                });
            }
            KeyCode::Char('e') | KeyCode::Enter => {
                if let Some(item) = items.get(m.selected) {
                    let mode = FormMode::Edit(item.id.clone());
                    m.form = match kind {
                        ManageKind::Groups => self.file.groups.get(&item.id).map(|g| {
                            Form::group(g, &self.file, &self.ids, mode).with_key_names(&self.keys)
                        }),
                        ManageKind::Identities => self
                            .ids
                            .get(&item.id)
                            .map(|i| Form::identity(i, mode).with_key_names(&self.keys)),
                        ManageKind::Keys => None,
                    };
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                if let Some(item) = items.get(m.selected) {
                    m.confirm = Some(item.id.clone());
                }
            }
            _ => {}
        }
    }

    fn manager_save(&mut self) {
        let Some(Modal::Manager(m)) = &mut self.modal else {
            return;
        };
        let Some(form) = &mut m.form else { return };
        if let Err(e) = form.normalize_key(&self.keys) {
            form.error = Some(e);
            return;
        }
        let editing = match &form.mode {
            FormMode::Edit(id) => Some(id.clone()),
            _ => None,
        };
        let result: Result<String, String> = match form.kind {
            FormKind::Group => form
                .build_group(&self.file, &self.ids, editing.as_deref())
                .and_then(|g| {
                    let mut file = self.file.clone();
                    let id = editing
                        .clone()
                        .unwrap_or_else(|| file.new_group_id(&g.name));
                    file.groups.insert(id.clone(), g);
                    file.save(&self.paths.hosts_file())
                        .map_err(|e| format!("Failed to save: {e:#}"))?;
                    self.file = file;
                    Ok(id)
                }),
            FormKind::Identity => {
                form.build_identity(&self.ids, editing.as_deref())
                    .and_then(|i| {
                        let mut ids = self.ids.clone();
                        let id = editing.clone().unwrap_or_else(|| ids.new_id(&i.name));
                        ids.identities.insert(id.clone(), i);
                        ids.save(&self.paths.identities_file())
                            .map_err(|e| format!("Failed to save: {e:#}"))?;
                        self.ids = ids;
                        Ok(id)
                    })
            }
            _ => return,
        };
        let Some(Modal::Manager(m)) = &mut self.modal else {
            return;
        };
        match result {
            Ok(id) => {
                m.form = None;
                let kind = m.kind;
                if let Some(pos) = self.manager_items(kind).iter().position(|i| i.id == id)
                    && let Some(Modal::Manager(m)) = &mut self.modal
                {
                    m.selected = pos;
                }
                self.reload_entries(None);
                let name = self
                    .manager_items(kind)
                    .into_iter()
                    .find(|i| i.id == id)
                    .map(|i| i.title)
                    .unwrap_or_default();
                self.flash(format!("{} \"{name}\" saved", kind_noun(kind)), false);
            }
            Err(e) => {
                if let Some(form) = &mut m.form {
                    form.error = Some(e);
                }
            }
        }
    }

    fn manager_delete(&mut self, kind: ManageKind, id: &str) {
        let name = self
            .manager_items(kind)
            .into_iter()
            .find(|i| i.id == id)
            .map(|i| i.title)
            .unwrap_or_default();
        let outcome: Result<(), String> = match kind {
            ManageKind::Keys => self.delete_key(id),
            ManageKind::Groups => {
                let (hosts, subs) = self.file.group_usage(id);
                if hosts + subs > 0 {
                    Err(format!(
                        "Group still in use (hosts: {hosts}, subgroups: {subs})"
                    ))
                } else {
                    let mut file = self.file.clone();
                    file.groups.remove(id);
                    file.save(&self.paths.hosts_file())
                        .map_err(|e| format!("{e:#}"))
                        .map(|_| self.file = file)
                }
            }
            ManageKind::Identities => {
                let used = self.file.identity_usage(id);
                if used > 0 {
                    Err(format!("Identity still in use (hosts/groups: {used})"))
                } else {
                    let mut ids = self.ids.clone();
                    ids.identities.remove(id);
                    let r = ids
                        .save(&self.paths.identities_file())
                        .map_err(|e| format!("{e:#}"));
                    if r.is_ok() {
                        self.ids = ids;
                        if self.vault.is_unlocked() {
                            let _ = self.vault.remove(&format!("identity/{id}/password"));
                        }
                    }
                    r
                }
            }
        };
        match outcome {
            Ok(()) => {
                self.reload_entries(None);
                let len = self.manager_items(kind).len();
                if let Some(Modal::Manager(m)) = &mut self.modal {
                    m.selected = m.selected.min(len.saturating_sub(1));
                }
                self.flash(format!("{} \"{name}\" deleted", kind_noun(kind)), false);
            }
            Err(e) => {
                if let Some(Modal::Manager(m)) = &mut self.modal {
                    m.error = Some(e);
                }
            }
        }
    }
}
