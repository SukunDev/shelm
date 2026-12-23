//! Permintaan interaksi dari proses koneksi ke UI.

use anyhow::{Result, anyhow};
use tokio::sync::{mpsc, oneshot};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    /// Host belum ada di known_hosts.
    UnknownHostKey {
        host: String,
        port: u16,
        /// `HostKeyAlias`: key disimpan dengan nama ini (M42).
        alias: Option<String>,
        algorithm: String,
        fingerprint: String,
    },
    Passphrase {
        path: String,
        retry: bool,
        vault_key: Option<String>,
    },
    Password {
        user: String,
        host: String,
        retry: bool,
        vault_key: Option<String>,
    },
    /// Satu pertanyaan login keyboard-interactive dari server (M26), mis.
    /// password lewat PAM atau kode 2FA. `name` dan `instructions` dari
    /// server (boleh kosong); `echo` = jawaban boleh terlihat saat diketik.
    /// `vault_key` hanya diisi untuk pertanyaan yang berupa password.
    KbdInteractive {
        user: String,
        host: String,
        name: String,
        instructions: String,
        text: String,
        echo: bool,
        retry: bool,
        vault_key: Option<String>,
    },
    /// Private key dari keychain; dijawab otomatis dari vault (tanpa input).
    VaultKey { name: String, vault_key: String },
    /// Rahasia lain yang hanya tersimpan di vault (mis. password SOCKS);
    /// dijawab otomatis, tidak pernah diketik. `label` untuk ditampilkan.
    VaultSecret { label: String, vault_key: String },
}

impl Prompt {
    /// Nama entri vault untuk rahasia yang diminta, bila ada.
    pub fn vault_key(&self) -> Option<&str> {
        match self {
            Prompt::Passphrase { vault_key, .. }
            | Prompt::Password { vault_key, .. }
            | Prompt::KbdInteractive { vault_key, .. } => vault_key.as_deref(),
            Prompt::VaultKey { vault_key, .. } | Prompt::VaultSecret { vault_key, .. } => {
                Some(vault_key)
            }
            Prompt::UnknownHostKey { .. } => None,
        }
    }

    /// `true` bila jawabannya hanya bisa datang dari vault (tidak diketik user).
    pub fn vault_only(&self) -> bool {
        matches!(self, Prompt::VaultKey { .. } | Prompt::VaultSecret { .. })
    }

    /// `true` bila ini percobaan ulang setelah rahasia sebelumnya ditolak.
    pub fn is_retry(&self) -> bool {
        matches!(
            self,
            Prompt::Passphrase { retry: true, .. }
                | Prompt::Password { retry: true, .. }
                | Prompt::KbdInteractive { retry: true, .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptReply {
    /// Terima host key; `save` = simpan ke known_hosts.
    Accept {
        save: bool,
    },
    Secret(String),
    Cancel,
}

#[derive(Debug)]
pub struct PromptRequest {
    /// Konteks pemanggil (mis. id tab) agar UI tahu prompt milik siapa.
    pub context: u64,
    pub prompt: Prompt,
    pub reply: oneshot::Sender<PromptReply>,
}

/// Saluran ke UI untuk menanyakan sesuatu kepada user.
#[derive(Debug, Clone)]
pub struct Prompter {
    tx: mpsc::Sender<PromptRequest>,
    context: u64,
}

impl Prompter {
    pub fn new(tx: mpsc::Sender<PromptRequest>) -> Self {
        Self { tx, context: 0 }
    }

    /// Salinan prompter dengan konteks tertentu.
    pub fn with_context(&self, context: u64) -> Self {
        Self {
            tx: self.tx.clone(),
            context,
        }
    }

    pub async fn ask(&self, prompt: Prompt) -> Result<PromptReply> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(PromptRequest {
                context: self.context,
                prompt,
                reply,
            })
            .await
            .map_err(|_| anyhow!("UI unavailable"))?;
        Ok(rx.await.unwrap_or(PromptReply::Cancel))
    }

    /// Tanya rahasia; `None` bila dibatalkan.
    pub async fn secret(&self, prompt: Prompt) -> Result<Option<String>> {
        Ok(match self.ask(prompt).await? {
            PromptReply::Secret(s) => Some(s),
            _ => None,
        })
    }
}
