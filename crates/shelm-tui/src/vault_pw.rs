//! Ganti master password vault (`P` di daftar host). Password lama selalu
//! diminta, walau vault sedang terbuka.

use crossterm::event::{KeyCode, KeyEvent};
use shelm_core::vault::{KdfInput, KdfParams, UnlockError, Vault, VaultKey};
use zeroize::Zeroizing;

use crate::app::{App, Modal};
use crate::session::AppEvent;
use crate::textinput::LineInput;

/// Hasil derivasi: (kunci lama, bahan KDF baru, kunci baru).
pub type RekeyKeys = (VaultKey, KdfInput, VaultKey);

pub struct PasswordModal {
    /// Lama, baru, ulangi.
    pub fields: [LineInput; 3],
    pub focus: usize,
    pub error: Option<String>,
    pub busy: bool,
}

impl PasswordModal {
    fn new() -> Self {
        Self {
            fields: [
                LineInput::masked(),
                LineInput::masked(),
                LineInput::masked(),
            ],
            focus: 0,
            error: None,
            busy: false,
        }
    }

    /// Validasi isian sebelum Argon2 dijalankan.
    fn validate(&self) -> Result<(), (usize, &'static str)> {
        let [old, new, again] = &self.fields;
        if old.text().is_empty() {
            return Err((0, "Enter your current password"));
        }
        if new.text().is_empty() {
            return Err((1, "Enter a new password"));
        }
        if new.text() != again.text() {
            return Err((2, "New passwords don't match"));
        }
        if new.text() == old.text() {
            return Err((1, "New password must differ"));
        }
        Ok(())
    }
}

impl App {
    /// Tombol `P` di daftar host.
    pub(crate) fn open_password_modal(&mut self) {
        if !self.vault.exists() {
            self.flash("Vault not created yet · press L", true);
            return;
        }
        self.modal = Some(Modal::VaultPassword(PasswordModal::new()));
    }

    pub(crate) fn password_modal_key(&mut self, k: KeyEvent) {
        let Some(Modal::VaultPassword(m)) = &mut self.modal else {
            return;
        };
        if m.busy {
            return;
        }
        match k.code {
            KeyCode::Esc => self.modal = None,
            KeyCode::Tab | KeyCode::Down => m.focus = (m.focus + 1) % 3,
            KeyCode::BackTab | KeyCode::Up => m.focus = (m.focus + 2) % 3,
            KeyCode::Enter if m.focus < 2 => m.focus += 1,
            KeyCode::Enter => match m.validate() {
                Err((field, msg)) => {
                    m.error = Some(msg.into());
                    if field == 2 {
                        m.fields[2].clear();
                    }
                    m.focus = field;
                }
                Ok(()) => {
                    let Some(old_input) = self.vault.kdf_input() else {
                        return;
                    };
                    let new_input = match Vault::new_kdf_input(KdfParams::default()) {
                        Ok(i) => i,
                        Err(e) => {
                            m.error = Some(format!("{e:#}"));
                            return;
                        }
                    };
                    let old = Zeroizing::new(m.fields[0].take());
                    let new = Zeroizing::new(m.fields[1].take());
                    m.fields[2].clear();
                    m.busy = true;
                    m.error = None;
                    let tx = self.tx.clone();
                    tokio::spawn(async move {
                        let result = tokio::task::spawn_blocking(move || {
                            let old_key = old_input.derive(&old)?;
                            let new_key = new_input.derive(&new)?;
                            Ok::<_, anyhow::Error>((old_key, new_input, new_key))
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| format!("{e:#}")));
                        let _ = tx.send(AppEvent::VaultRekey(result)).await;
                    });
                }
            },
            _ => {
                let i = m.focus;
                m.fields[i].handle_key(&k);
            }
        }
    }

    pub(crate) fn on_vault_rekey(&mut self, result: Result<RekeyKeys, String>) {
        let outcome = result.and_then(|(old, kdf, new)| {
            self.vault.rekey(old, kdf, new).map_err(|e| match e {
                UnlockError::WrongPassword => "Wrong current password".to_string(),
                UnlockError::Other(e) => e,
            })
        });
        match outcome {
            Ok(()) => {
                if matches!(self.modal, Some(Modal::VaultPassword(_))) {
                    self.modal = None;
                }
                self.flash("Master password changed", false);
                self.reload_entries(None);
                // Kunci lama di keyring OS tidak berlaku lagi (M43).
                self.keyring_refresh();
            }
            Err(e) => {
                if let Some(Modal::VaultPassword(m)) = &mut self.modal {
                    m.busy = false;
                    m.error = Some(e);
                    m.focus = 0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modal(old: &str, new: &str, again: &str) -> PasswordModal {
        let mut m = PasswordModal::new();
        m.fields = [
            LineInput::new(old),
            LineInput::new(new),
            LineInput::new(again),
        ];
        m
    }

    #[test]
    fn validation_rules() {
        assert_eq!(
            modal("", "baru-12345", "baru-12345").validate(),
            Err((0, "Enter your current password"))
        );
        assert_eq!(
            modal("lama", "", "").validate(),
            Err((1, "Enter a new password"))
        );
        // Tanpa batas panjang minimum.
        assert!(modal("lama", "x", "x").validate().is_ok());
        assert_eq!(
            modal("lama", "baru-12345", "baru-99999").validate(),
            Err((2, "New passwords don't match"))
        );
        assert_eq!(
            modal("sama-12345", "sama-12345", "sama-12345").validate(),
            Err((1, "New password must differ"))
        );
        assert!(modal("lama", "baru-12345", "baru-12345").validate().is_ok());
    }
}
