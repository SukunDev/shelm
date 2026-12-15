//! Tab Keychain di dialog Kelola: buat, impor, ganti nama, hapus, dan salin
//! public key. Private key disimpan di vault (`key/<id>`), metadata di keys.toml.

use crossterm::event::{KeyCode, KeyEvent};
use shelm_core::keys::VAULT_PREFIX;
use shelm_core::{KeyRef, KeysFile, expand_tilde};
use shelm_ssh::keys::{self, ImportError, KeyMaterial};

use crate::app::{App, Modal};
use crate::copy::osc52;
use crate::form::{Form, FormAction, FormKind, FormMode};
use crate::manage::{Item, Manager};
use crate::textinput::LineInput;
use crate::vault_ui::VaultModal;

/// Impor yang menunggu passphrase.
pub struct PendingImport {
    pub name: String,
    pub text: zeroize::Zeroizing<String>,
    pub input: LineInput,
    pub error: Option<String>,
}

impl App {
    /// Jumlah host/grup/identitas/defaults yang memakai key keychain ini.
    pub(crate) fn key_usage(&self, id: &str) -> usize {
        let want = format!("{VAULT_PREFIX}{id}");
        let is = |v: &Option<String>| v.as_deref().map(str::trim) == Some(want.as_str());
        self.file.hosts.values().filter(|h| is(&h.key)).count()
            + self.file.groups.values().filter(|g| is(&g.key)).count()
            + self.ids.identities.values().filter(|i| is(&i.key)).count()
            + usize::from(is(&self.file.defaults.key))
    }

    pub(crate) fn keychain_items(&self) -> Vec<Item> {
        self.keys
            .keys
            .iter()
            .map(|(id, k)| {
                let fp: String = k.fingerprint.chars().take(20).collect();
                let stored = if self.vault.contains(&KeyRef::vault_entry(id)) {
                    ""
                } else {
                    " · ⚠ tidak ada di vault"
                };
                Item {
                    id: id.clone(),
                    title: k.name.clone(),
                    detail: format!(
                        "{} · {fp}… · dipakai {}{stored}",
                        k.algorithm,
                        self.key_usage(id)
                    ),
                }
            })
            .collect()
    }

    /// Operasi yang menyentuh private key butuh vault terbuka.
    fn require_vault(&mut self) -> bool {
        if self.vault.is_unlocked() {
            return true;
        }
        let create = !self.vault.exists();
        self.modal = Some(Modal::Vault(VaultModal::new(create, Vec::new())));
        self.flash(
            "Buka vault dulu, lalu buka Keychain lagi (m → Tab → Tab)",
            false,
        );
        false
    }

    pub(crate) fn keychain_key(&mut self, k: KeyEvent) {
        let Some(Modal::Manager(m)) = &mut self.modal else {
            return;
        };

        if let Some(p) = &mut m.passphrase {
            match k.code {
                KeyCode::Esc => m.passphrase = None,
                KeyCode::Enter => {
                    let pass = zeroize::Zeroizing::new(p.input.take());
                    match keys::import(&p.text, Some(&pass), &p.name) {
                        Ok(mat) => {
                            m.passphrase = None;
                            self.store_key(mat, None);
                        }
                        Err(e) => p.error = Some(e.to_string()),
                    }
                }
                _ => {
                    p.input.handle_key(&k);
                }
            }
            return;
        }
        if let Some(form) = &mut m.form {
            match form.handle_key(&k) {
                FormAction::Submit => self.keychain_submit(),
                FormAction::Cancel => m.form = None,
                FormAction::None => {}
            }
            return;
        }
        if let Some(id) = m.confirm.take() {
            if matches!(k.code, KeyCode::Char('y') | KeyCode::Enter) {
                self.keychain_delete_confirmed(&id);
            }
            return;
        }

        let items = self.manager_items(crate::manage::ManageKind::Keys);
        let usage: Vec<usize> = items.iter().map(|i| self.key_usage(&i.id)).collect();
        let Some(Modal::Manager(m)) = &mut self.modal else {
            return;
        };
        m.error = None;
        let len = items.len();
        let sel = items.get(m.selected).map(|i| i.id.clone());
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
            KeyCode::Tab => *m = Manager::new(crate::manage::ManageKind::Groups),
            KeyCode::Char('j') | KeyCode::Down if len > 0 => {
                m.selected = (m.selected + 1).min(len - 1)
            }
            KeyCode::Char('k') | KeyCode::Up => m.selected = m.selected.saturating_sub(1),
            KeyCode::Char('g') | KeyCode::Char('n') => {
                if self.require_vault()
                    && let Some(Modal::Manager(m)) = &mut self.modal
                {
                    m.form = Some(Form::key_name("", FormMode::New));
                }
            }
            KeyCode::Char('i') => {
                if self.require_vault()
                    && let Some(Modal::Manager(m)) = &mut self.modal
                {
                    m.form = Some(Form::key_import());
                }
            }
            KeyCode::Char('e') => {
                if let Some(id) = sel {
                    let name = self.keys.keys[&id].name.clone();
                    m.form = Some(Form::key_name(&name, FormMode::Edit(id)));
                }
            }
            KeyCode::Char('c') | KeyCode::Enter => {
                if let Some(id) = sel {
                    let public = self.keys.keys[&id].public.clone();
                    self.clipboard_out.push(osc52(&public));
                    self.flash(
                        "Public key disalin ke clipboard (tempel ke ~/.ssh/authorized_keys server)",
                        false,
                    );
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                if let Some(id) = sel {
                    let used = usage[m.selected];
                    if used > 0 {
                        m.error = Some(format!("Key masih dipakai {used} host/grup/identitas"));
                    } else {
                        m.confirm = Some(id);
                    }
                }
            }
            _ => {}
        }
    }

    fn keychain_submit(&mut self) {
        let Some(Modal::Manager(m)) = &mut self.modal else {
            return;
        };
        let Some(form) = &mut m.form else { return };
        let Some(name) = form.value(0) else {
            form.error = Some("Nama wajib diisi".into());
            return;
        };
        if let Some(other) = self.keys.find(&name)
            && form.mode != FormMode::Edit(other.clone())
        {
            form.error = Some(format!("Nama sudah dipakai ({other})"));
            return;
        }
        match (form.kind, form.mode.clone()) {
            (FormKind::KeyName, FormMode::Edit(id)) => {
                let mut keys = self.keys.clone();
                if let Some(k) = keys.keys.get_mut(&id) {
                    k.name = name;
                }
                m.form = None;
                self.save_keys(keys, "Nama key diganti");
            }
            (FormKind::KeyName, _) => match keys::generate_ed25519(&name) {
                Ok(mat) => {
                    m.form = None;
                    self.store_key(mat, None);
                }
                Err(e) => form.error = Some(format!("{e:#}")),
            },
            (FormKind::KeyImport, _) => {
                let Some(path) = form.value(1) else {
                    form.error = Some("Path file wajib diisi".into());
                    return;
                };
                let text = match std::fs::read_to_string(expand_tilde(&path)) {
                    Ok(t) => zeroize::Zeroizing::new(t),
                    Err(e) => {
                        form.error = Some(format!("Gagal membaca {path}: {e}"));
                        return;
                    }
                };
                match keys::import(&text, None, &name) {
                    Ok(mat) => {
                        m.form = None;
                        self.store_key(mat, None);
                    }
                    Err(ImportError::NeedPassphrase) => {
                        m.form = None;
                        m.passphrase = Some(PendingImport {
                            name,
                            text,
                            input: LineInput::masked(),
                            error: None,
                        });
                    }
                    Err(e) => form.error = Some(e.to_string()),
                }
            }
            _ => {}
        }
    }

    /// Simpan private key ke vault dan metadata ke keys.toml. Mengembalikan id.
    pub(crate) fn store_key(&mut self, mat: KeyMaterial, quiet: Option<()>) -> Option<String> {
        if let Some(id) = self.keys.find_fingerprint(&mat.meta.fingerprint) {
            if quiet.is_none() {
                self.flash(
                    format!(
                        "Key ini sudah ada di keychain: {}",
                        self.keys.keys[&id].name
                    ),
                    true,
                );
            }
            return Some(id);
        }
        let mut keys = self.keys.clone();
        let id = keys.new_id(&mat.meta.name);
        if let Err(e) = self
            .vault
            .set(&KeyRef::vault_entry(&id), &mat.private_openssh)
        {
            self.flash(format!("Gagal menyimpan ke vault: {e:#}"), true);
            return None;
        }
        let name = mat.meta.name.clone();
        keys.keys.insert(id.clone(), mat.meta);
        if quiet.is_none() {
            self.save_keys(
                keys,
                &format!("Key \"{name}\" disimpan di keychain · c = salin public key"),
            );
            let pos = self.keychain_sorted_ids().iter().position(|i| i == &id);
            if let (Some(Modal::Manager(m)), Some(pos)) = (&mut self.modal, pos) {
                m.selected = pos;
            }
        } else if let Err(e) = keys.save(&self.paths.keys_file()) {
            self.flash(format!("Gagal menyimpan keys.toml: {e:#}"), true);
            return None;
        } else {
            self.keys = keys;
        }
        Some(id)
    }

    fn keychain_sorted_ids(&self) -> Vec<String> {
        self.manager_items(crate::manage::ManageKind::Keys)
            .into_iter()
            .map(|i| i.id)
            .collect()
    }

    fn save_keys(&mut self, keys: KeysFile, msg: &str) {
        match keys.save(&self.paths.keys_file()) {
            Ok(()) => {
                self.keys = keys;
                self.reload_entries(None);
                self.flash(msg, false);
            }
            Err(e) => self.flash(format!("Gagal menyimpan: {e:#}"), true),
        }
    }

    fn keychain_delete_confirmed(&mut self, id: &str) {
        if !self.require_vault() {
            return;
        }
        let _ = self.vault.remove(&KeyRef::vault_entry(id));
        let mut keys = self.keys.clone();
        keys.keys.remove(id);
        self.save_keys(keys, "Key dihapus dari keychain");
        let len = self.keys.keys.len();
        if let Some(Modal::Manager(m)) = &mut self.modal {
            m.selected = m.selected.min(len.saturating_sub(1));
        }
    }

    /// Dipanggil manager_delete untuk tab Keys (konfirmasi sudah lewat).
    pub(crate) fn delete_key(&mut self, id: &str) -> Result<(), String> {
        self.keychain_delete_confirmed(id);
        Ok(())
    }
}
