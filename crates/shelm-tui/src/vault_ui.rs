//! Integrasi vault dengan UI: isi otomatis rahasia tersimpan, unlock malas
//! (master password diminta hanya saat dibutuhkan), dan tawaran menyimpan
//! password setelah login berhasil.

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent};
use shelm_core::vault::{KdfInput, KdfParams, UnlockError, Vault, VaultKey};
use shelm_ssh::{Prompt, PromptReply, PromptRequest};
use zeroize::Zeroizing;

use crate::app::{ActivePrompt, App, Modal};
use crate::session::{AppEvent, PaneId};
use crate::textinput::LineInput;

/// Vault dikunci otomatis setelah tidak dipakai selama ini.
pub const AUTO_LOCK: Duration = Duration::from_secs(15 * 60);

/// Rahasia yang menunggu disimpan: (nama entri, nilai).
pub type PendingSecret = (String, Zeroizing<String>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptStage {
    /// Minta rahasia ke user.
    Ask,
    /// Rahasia ada di vault yang terkunci: minta master password dulu.
    Unlock,
}

pub enum KdfPurpose {
    PromptUnlock,
    ModalUnlock,
    ModalCreate(KdfInput),
}

/// Dialog membuat / membuka vault (untuk menyimpan rahasia atau manual).
pub struct VaultModal {
    pub create: bool,
    pub master: LineInput,
    pub confirm: LineInput,
    pub focus: usize,
    pub error: Option<String>,
    pub busy: bool,
    pub pending: Vec<PendingSecret>,
    /// Kalimat pembuka saat ada rahasia yang akan disimpan.
    pub note: &'static str,
}

impl VaultModal {
    pub fn new(create: bool, pending: Vec<PendingSecret>) -> Self {
        Self {
            create,
            master: LineInput::masked(),
            confirm: LineInput::masked(),
            focus: 0,
            error: None,
            busy: false,
            pending,
            note: "Login succeeded. Save password to the vault?",
        }
    }

    /// Ganti kalimat pembuka (mis. untuk rahasia yang bukan password login).
    pub fn with_note(mut self, note: &'static str) -> Self {
        self.note = note;
        self
    }
}

enum ModalStep {
    Nothing,
    Close { dropped: usize },
    Derive(Zeroizing<String>, KdfPurpose),
}

impl App {
    /// Prompt baru dari proses koneksi.
    pub(crate) fn on_prompt_request(&mut self, req: PromptRequest) {
        // Percobaan otomatis: hanya jawab dari vault yang sudah terbuka.
        if self.silent_ctx.contains(&req.context) {
            let answer = req
                .prompt
                .vault_key()
                .filter(|_| !req.prompt.is_retry() && self.vault.is_unlocked())
                .map(str::to_string)
                .and_then(|k| self.vault.get(&k));
            match answer {
                Some(v) => {
                    let _ = req.reply.send(PromptReply::Secret(v));
                }
                None => {
                    self.silent_blocked.insert(req.context);
                    let _ = req.reply.send(PromptReply::Cancel);
                }
            }
            return;
        }
        // Key keychain: tidak pernah diketik user. Isi dari vault, minta
        // master password bila terkunci, atau gagalkan bila tidak ada.
        if req.prompt.vault_only()
            && let Some(vault_key) = req.prompt.vault_key()
        {
            if !self.vault.contains(vault_key) {
                let _ = req.reply.send(PromptReply::Cancel);
                return;
            }
            if self.vault.is_unlocked() {
                let reply = self
                    .vault
                    .get(vault_key)
                    .map(PromptReply::Secret)
                    .unwrap_or(PromptReply::Cancel);
                let _ = req.reply.send(reply);
                return;
            }
            let input = LineInput::masked();
            self.keyring_fetch();
            self.prompts.push_back(ActivePrompt {
                req,
                input,
                stage: PromptStage::Unlock,
                save: false,
                error: None,
                busy: false,
            });
            return;
        }
        let mut stage = PromptStage::Ask;
        if let Some(key) = req.prompt.vault_key().map(str::to_string)
            && !req.prompt.is_retry()
            && self.vault.contains(&key)
        {
            if self.vault.is_unlocked() {
                if let Some(v) = self.vault.get(&key) {
                    let _ = req.reply.send(PromptReply::Secret(v));
                    return;
                }
            } else {
                stage = PromptStage::Unlock;
                self.keyring_fetch();
            }
        }
        let input = match req.prompt {
            // Server minta jawaban terlihat (mis. username, kode yang diketik).
            Prompt::UnknownHostKey { .. } | Prompt::KbdInteractive { echo: true, .. } => {
                LineInput::default()
            }
            _ => LineInput::masked(),
        };
        self.prompts.push_back(ActivePrompt {
            req,
            input,
            stage,
            save: true,
            error: None,
            busy: false,
        });
    }

    /// Tombol untuk prompt password / passphrase.
    pub(crate) fn secret_prompt_key(&mut self, k: KeyEvent) {
        let Some(p) = self.prompts.front_mut() else {
            return;
        };
        if p.busy {
            return;
        }
        match p.stage {
            PromptStage::Unlock => match k.code {
                KeyCode::Enter => {
                    let master = Zeroizing::new(p.input.take());
                    p.busy = true;
                    p.error = None;
                    self.start_kdf(master, KdfPurpose::PromptUnlock);
                }
                KeyCode::Esc if p.req.prompt.vault_only() => {
                    // Rahasia ini tidak bisa diketik: batalkan pemakaiannya.
                    if let Some(p) = self.prompts.pop_front() {
                        let _ = p.req.reply.send(PromptReply::Cancel);
                    }
                }
                KeyCode::Esc => {
                    // Lewati vault: ketik rahasia secara manual.
                    p.stage = PromptStage::Ask;
                    p.input.clear();
                    p.error = None;
                }
                _ => {
                    p.input.handle_key(&k);
                }
            },
            PromptStage::Ask => match k.code {
                KeyCode::Tab if p.req.prompt.vault_key().is_some() => p.save = !p.save,
                KeyCode::Enter => {
                    let secret = p.input.take();
                    let Some(p) = self.prompts.pop_front() else {
                        return;
                    };
                    if let Some(key) = p.req.prompt.vault_key() {
                        // Jawaban terbaru menggantikan yang lama: password salah
                        // dari percobaan sebelumnya tidak boleh ikut tersimpan,
                        // juga bila "save" dimatikan di percobaan ini.
                        let list = self.pending_saves.entry(p.req.context).or_default();
                        list.retain(|(k, _)| k != key);
                        if p.save {
                            list.push((key.to_string(), Zeroizing::new(secret.clone())));
                        }
                    }
                    let _ = p.req.reply.send(PromptReply::Secret(secret));
                }
                KeyCode::Esc => {
                    if let Some(p) = self.prompts.pop_front() {
                        let _ = p.req.reply.send(PromptReply::Cancel);
                    }
                }
                _ => {
                    p.input.handle_key(&k);
                }
            },
        }
    }

    /// Turunkan kunci di thread terpisah (Argon2id sengaja lambat).
    fn start_kdf(&self, master: Zeroizing<String>, purpose: KdfPurpose) {
        let input = match &purpose {
            KdfPurpose::ModalCreate(i) => i.clone(),
            _ => match self.vault.kdf_input() {
                Some(i) => i,
                None => return,
            },
        };
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(move || input.derive(&master))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| format!("{e:#}")));
            let _ = tx.send(AppEvent::VaultKey(purpose, result)).await;
        });
    }

    pub(crate) fn on_vault_key(&mut self, purpose: KdfPurpose, result: Result<VaultKey, String>) {
        let outcome: Result<(), String> = match (purpose, result) {
            (_, Err(e)) => Err(e),
            (KdfPurpose::ModalCreate(input), Ok(key)) => self
                .vault
                .create_with_key(input, key)
                .map_err(|e| format!("{e:#}")),
            (_, Ok(key)) => self.vault.unlock_with_key(key).map_err(|e| match e {
                UnlockError::WrongPassword => "Wrong master password".to_string(),
                UnlockError::Other(e) => e,
            }),
        };
        match outcome {
            Ok(()) => {
                self.after_unlock();
                // Master password baru saja diketik: perbarui keyring OS (M43).
                self.keyring_refresh();
            }
            Err(e) => {
                // Tampilkan error di dialog yang sedang menunggu.
                if let Some(p) = self.prompts.iter_mut().find(|p| p.busy) {
                    p.busy = false;
                    p.error = Some(e);
                } else if let Some(Modal::Vault(m)) = &mut self.modal {
                    m.busy = false;
                    m.error = Some(e);
                }
            }
        }
    }

    pub(crate) fn after_unlock(&mut self) {
        // Jawab semua prompt yang menunggu vault.
        let mut i = 0;
        while i < self.prompts.len() {
            if self.prompts[i].stage == PromptStage::Unlock {
                let key = self.prompts[i].req.prompt.vault_key().map(str::to_string);
                if let Some(v) = key.and_then(|k| self.vault.get(&k))
                    && let Some(p) = self.prompts.remove(i)
                {
                    let _ = p.req.reply.send(PromptReply::Secret(v));
                    continue;
                }
                if self.prompts[i].req.prompt.vault_only() {
                    if let Some(p) = self.prompts.remove(i) {
                        let _ = p.req.reply.send(PromptReply::Cancel);
                    }
                    continue;
                }
                let p = &mut self.prompts[i];
                p.stage = PromptStage::Ask;
                p.busy = false;
            }
            i += 1;
        }
        let pending = match self.modal.take() {
            Some(Modal::Vault(m)) => m.pending,
            other => {
                self.modal = other;
                Vec::new()
            }
        };
        if pending.is_empty() {
            self.flash("Vault unlocked", false);
        } else {
            self.write_secrets(pending);
        }
        self.reload_entries(None);
    }

    fn write_secrets(&mut self, items: Vec<PendingSecret>) {
        let n = items.len();
        for (k, v) in items {
            if let Err(e) = self.vault.set(&k, &v) {
                self.flash(format!("Failed to save to vault: {e:#}"), true);
                return;
            }
        }
        let what = if n == 1 {
            "Password".to_string()
        } else {
            format!("{n} secrets")
        };
        self.flash(format!("{what} saved to vault"), false);
        self.reload_entries(None);
    }

    /// Dipanggil saat tab berhasil terhubung: simpan rahasia yang dicentang.
    pub(crate) fn save_pending_for(&mut self, tab: PaneId) {
        let Some(items) = self.pending_saves.remove(&tab) else {
            return;
        };
        if items.is_empty() {
            return;
        }
        if self.vault.is_unlocked() {
            self.write_secrets(items);
        } else if let Some(Modal::Vault(m)) = &mut self.modal {
            m.pending.extend(items);
        } else if self.modal.is_none() {
            self.modal = Some(Modal::Vault(VaultModal::new(!self.vault.exists(), items)));
        } else {
            self.flash(
                "Password not saved: close the dialog and log in again",
                true,
            );
        }
    }

    pub(crate) fn discard_pending_for(&mut self, tab: PaneId) {
        self.pending_saves.remove(&tab);
    }

    pub(crate) fn vault_modal_key(&mut self, k: KeyEvent) {
        let step = {
            let Some(Modal::Vault(m)) = &mut self.modal else {
                return;
            };
            if m.busy {
                return;
            }
            match k.code {
                KeyCode::Esc => ModalStep::Close {
                    dropped: m.pending.len(),
                },
                KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down if m.create => {
                    m.focus ^= 1;
                    ModalStep::Nothing
                }
                KeyCode::Enter if m.create && m.focus == 0 => {
                    m.focus = 1;
                    ModalStep::Nothing
                }
                KeyCode::Enter if m.create => {
                    if m.master.text().is_empty() {
                        m.error = Some("Enter a master password".into());
                        ModalStep::Nothing
                    } else if m.master.text() != m.confirm.text() {
                        m.error = Some("Passwords don't match".into());
                        m.confirm.clear();
                        ModalStep::Nothing
                    } else {
                        match Vault::new_kdf_input(KdfParams::default()) {
                            Ok(input) => {
                                m.busy = true;
                                m.error = None;
                                m.confirm.clear();
                                ModalStep::Derive(
                                    Zeroizing::new(m.master.take()),
                                    KdfPurpose::ModalCreate(input),
                                )
                            }
                            Err(e) => {
                                m.error = Some(format!("{e:#}"));
                                ModalStep::Nothing
                            }
                        }
                    }
                }
                KeyCode::Enter => {
                    m.busy = true;
                    m.error = None;
                    ModalStep::Derive(Zeroizing::new(m.master.take()), KdfPurpose::ModalUnlock)
                }
                _ => {
                    let field = if m.focus == 0 {
                        &mut m.master
                    } else {
                        &mut m.confirm
                    };
                    field.handle_key(&k);
                    ModalStep::Nothing
                }
            }
        };
        match step {
            ModalStep::Nothing => {}
            ModalStep::Close { dropped } => {
                self.modal = None;
                if dropped > 0 {
                    self.flash("Password not saved", false);
                }
            }
            ModalStep::Derive(master, purpose) => self.start_kdf(master, purpose),
        }
    }

    /// Tombol `L` di daftar host: kunci, atau buka/buat vault.
    pub(crate) fn toggle_vault(&mut self) {
        if self.vault.is_unlocked() {
            self.vault.lock();
            if self.keyring_on() {
                self.flash(
                    "Vault locked · unlocks again from system keyring when needed",
                    false,
                );
            } else {
                self.flash("Vault locked", false);
            }
        } else {
            self.modal = Some(Modal::Vault(VaultModal::new(
                !self.vault.exists(),
                Vec::new(),
            )));
            self.keyring_fetch();
        }
    }

    pub(crate) fn auto_lock_tick(&mut self) {
        if self.vault.lock_if_idle(AUTO_LOCK) {
            self.flash("Vault auto-locked after 15m idle", false);
        }
    }
}
