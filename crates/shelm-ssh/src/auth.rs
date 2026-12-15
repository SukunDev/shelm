use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};
use russh::keys::{self, PrivateKey, PrivateKeyWithHashAlg};
use shelm_core::{HostTarget, KeyRef};
use tracing::{debug, info};

use crate::Handle;
use crate::prompt::{Prompt, Prompter};

/// Muat key file; minta passphrase bila terenkripsi (maks 3 percobaan).
async fn load_file_key(path: &Path, prompter: &Prompter) -> Result<Option<PrivateKey>> {
    match keys::load_secret_key(path, None) {
        Ok(k) => Ok(Some(k)),
        Err(keys::Error::KeyIsEncrypted) => {
            let vault_key = Some(format!("keyfile:{}/passphrase", path.display()));
            for attempt in 0..3 {
                let prompt = Prompt::Passphrase {
                    path: path.display().to_string(),
                    retry: attempt > 0,
                    vault_key: vault_key.clone(),
                };
                let Some(pass) = prompter.secret(prompt).await? else {
                    return Ok(None);
                };
                match keys::load_secret_key(path, Some(&pass)) {
                    Ok(k) => return Ok(Some(k)),
                    Err(e) => debug!(error = %e, "passphrase salah"),
                }
            }
            Ok(None)
        }
        Err(e) => {
            debug!(error = %e, path = %path.display(), "gagal membaca key file");
            Ok(None)
        }
    }
}

/// Ambil private key dari keychain (vault) lewat UI.
async fn load_vault_key(id: &str, prompter: &Prompter) -> Result<Option<PrivateKey>> {
    let prompt = Prompt::VaultKey {
        name: id.to_string(),
        vault_key: KeyRef::vault_entry(id),
    };
    match prompter.secret(prompt).await? {
        Some(pem) => Ok(Some(crate::keys::parse_private(&pem)?)),
        None => {
            bail!("key \"{id}\" tidak tersedia (vault terkunci atau key tidak ada di keychain)")
        }
    }
}

/// Autentikasi berurutan: private key (file atau keychain) → password.
/// ssh-agent sistem sengaja tidak dipakai agar shelm terisolasi dari SSH lokal.
pub async fn authenticate(
    handle: &mut Handle,
    target: &HostTarget,
    prompter: &Prompter,
) -> Result<()> {
    let user = target.user.as_str();
    let rsa_hash = handle.best_supported_rsa_hash().await?.flatten();

    let key = match &target.key {
        Some(KeyRef::File(path)) => load_file_key(path, prompter).await?,
        Some(KeyRef::Vault(id)) => load_vault_key(id, prompter).await?,
        None => None,
    };
    if let Some(key) = key {
        let res = handle
            .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), rsa_hash))
            .await?;
        if res.success() {
            info!("auth berhasil dengan private key");
            return Ok(());
        }
        debug!("private key ditolak server");
    }

    for attempt in 0..3 {
        let prompt = Prompt::Password {
            user: user.into(),
            host: target.host.clone(),
            retry: attempt > 0,
            vault_key: target.password_key(),
        };
        let Some(pass) = prompter.secret(prompt).await? else {
            bail!("autentikasi dibatalkan");
        };
        if handle.authenticate_password(user, pass).await?.success() {
            info!("auth berhasil dengan password");
            return Ok(());
        }
    }
    bail!(
        "semua metode autentikasi gagal untuk {user}@{}",
        target.host
    )
}
