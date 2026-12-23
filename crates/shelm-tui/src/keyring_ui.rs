//! Keyring OS untuk kunci vault (M43): aktifkan / matikan lewat palette,
//! buka vault otomatis dari keyring, dan perbarui isinya setelah master
//! password diketik atau diganti. Lihat [`crate::os_keyring`].

use shelm_core::vault::{UnlockError, VaultKey};

use crate::app::App;
use crate::session::AppEvent;

pub enum KeyringEvent {
    Fetched(Result<Option<VaultKey>, String>),
    /// `enable` = disimpan karena user mengaktifkan fitur (bukan pembaruan
    /// otomatis setelah unlock / ganti password).
    Stored {
        result: Result<(), String>,
        enable: bool,
    },
    Forgot(Result<usize, String>),
}

impl App {
    pub(crate) fn keyring_on(&self) -> bool {
        self.settings.vault_keyring && !self.settings_broken
    }

    /// Coba buka vault dari keyring (tidak memblokir). Dipanggil saat start,
    /// saat prompt butuh vault yang terkunci, dan saat `L`.
    pub(crate) fn keyring_fetch(&mut self) {
        if !self.keyring_on()
            || self.keyring_busy
            || self.vault.is_unlocked()
            || !self.vault.exists()
        {
            return;
        }
        self.keyring_busy = true;
        let path = self.vault.path().to_path_buf();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let r = crate::os_keyring::fetch(&path).await;
            let _ = tx.send(AppEvent::Keyring(KeyringEvent::Fetched(r))).await;
        });
    }

    /// Simpan kunci vault yang sedang terbuka ke keyring.
    fn keyring_store(&mut self, enable: bool) {
        let Some(key) = self.vault.current_key() else {
            return;
        };
        let path = self.vault.path().to_path_buf();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = crate::os_keyring::store(&path, key).await;
            let _ = tx
                .send(AppEvent::Keyring(KeyringEvent::Stored { result, enable }))
                .await;
        });
    }

    /// Setelah master password diketik (unlock / buat vault) atau diganti:
    /// perbarui kunci di keyring bila fitur aktif.
    pub(crate) fn keyring_refresh(&mut self) {
        if self.keyring_on() {
            self.keyring_store(false);
        }
    }

    /// Palette: "Remember vault key in system keyring".
    pub(crate) fn keyring_remember(&mut self) {
        if self.settings_broken {
            self.flash(
                format!(
                    "System keyring not turned on: {}",
                    crate::app::SETTINGS_BROKEN
                ),
                true,
            );
        } else if !self.vault.is_unlocked() {
            self.flash("Unlock the vault first, then try again", true);
        } else {
            self.flash(
                "Saving vault key to system keyring (unlock it on your desktop if asked)…",
                false,
            );
            self.keyring_store(true);
        }
    }

    /// Palette: "Forget vault key in system keyring". Fitur dimatikan walau
    /// keyring tidak bisa dihubungi.
    pub(crate) fn keyring_forget(&mut self) {
        let path = self.vault.path().to_path_buf();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let r = crate::os_keyring::forget(&path).await;
            let _ = tx.send(AppEvent::Keyring(KeyringEvent::Forgot(r))).await;
        });
    }

    fn set_keyring_setting(&mut self, on: bool) -> Result<(), String> {
        if self.settings.vault_keyring == on {
            return Ok(());
        }
        if self.settings_broken {
            return Err(crate::app::SETTINGS_BROKEN.into());
        }
        let mut s = self.settings.clone();
        s.vault_keyring = on;
        s.save(&self.paths.settings_file())
            .map_err(|e| format!("{e:#}"))?;
        self.settings = s;
        Ok(())
    }

    pub(crate) fn on_keyring(&mut self, ev: KeyringEvent) {
        match ev {
            KeyringEvent::Fetched(r) => {
                self.keyring_busy = false;
                match r {
                    Ok(Some(key)) if !self.vault.is_unlocked() => {
                        match self.vault.unlock_with_key(key) {
                            Ok(()) => {
                                tracing::info!("vault dibuka dari keyring OS");
                                self.after_unlock();
                                self.flash("Vault unlocked from system keyring", false);
                            }
                            Err(UnlockError::WrongPassword) => {
                                // Kunci basi (mis. vault dibuat ulang): diganti
                                // saat master password diketik berikutnya.
                                tracing::warn!("kunci di keyring OS tidak cocok dengan vault");
                                self.flash(
                                    "Vault key in system keyring is out of date · enter the master password",
                                    true,
                                );
                            }
                            Err(UnlockError::Other(e)) => {
                                tracing::warn!(error = %e, "membuka vault dari keyring");
                            }
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!(error = %e, "mengambil kunci dari keyring OS");
                        if !self.keyring_warned {
                            self.keyring_warned = true;
                            self.flash(format!("Vault not unlocked: {e}"), true);
                        }
                    }
                }
            }
            KeyringEvent::Stored { result, enable } => match (result, enable) {
                (Ok(()), true) => match self.set_keyring_setting(true) {
                    Ok(()) => self.flash("Vault key saved to system keyring", false),
                    Err(e) => self.flash(format!("Vault key saved, but not turned on: {e}"), true),
                },
                (Ok(()), false) => tracing::info!("kunci vault di keyring OS diperbarui"),
                (Err(e), true) => self.flash(format!("Failed to save vault key: {e}"), true),
                (Err(e), false) => {
                    tracing::warn!(error = %e, "memperbarui keyring OS");
                    self.flash(format!("Failed to update stored vault key: {e}"), true);
                }
            },
            KeyringEvent::Forgot(r) => {
                let setting = self.set_keyring_setting(false);
                // Walau settings.toml gagal ditulis, jangan simpan ulang kunci
                // di sesi ini (keyring_refresh membaca setelan di memori).
                self.settings.vault_keyring = false;
                match (r, setting) {
                    (Ok(0), Ok(())) => {
                        self.flash("No vault key in system keyring · turned off", false)
                    }
                    (Ok(_), Ok(())) => self.flash("Vault key removed from system keyring", false),
                    (Err(e), Ok(())) => {
                        self.flash(format!("Turned off, but vault key not removed: {e}"), true)
                    }
                    (Ok(_), Err(e)) => {
                        self.flash(format!("Vault key removed, but not turned off: {e}"), true)
                    }
                    (Err(_), Err(e)) => {
                        self.flash(format!("System keyring not turned off: {e}"), true)
                    }
                }
            }
        }
    }
}
