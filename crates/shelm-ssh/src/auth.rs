use std::sync::Arc;

use anyhow::{Result, bail};
use russh::keys::agent::client::AgentClient;
use russh::keys::{self, PrivateKeyWithHashAlg};
use shelm_core::HostTarget;
use tracing::{debug, info};

use crate::Connection;
use crate::prompt::{Prompt, Prompter};

/// Coba autentikasi berurutan: key file → ssh-agent → password.
pub async fn authenticate(
    handle: &mut Connection,
    target: &HostTarget,
    prompter: &Prompter,
) -> Result<()> {
    let user = target.user.as_str();
    let rsa_hash = handle.best_supported_rsa_hash().await?.flatten();

    if let Some(path) = &target.identity_file {
        let key = match keys::load_secret_key(path, None) {
            Ok(k) => Some(k),
            Err(keys::Error::KeyIsEncrypted) => {
                let vault_key = Some(format!("keyfile:{}/passphrase", path.display()));
                let mut loaded = None;
                for attempt in 0..3 {
                    let prompt = Prompt::Passphrase {
                        path: path.display().to_string(),
                        retry: attempt > 0,
                        vault_key: vault_key.clone(),
                    };
                    let Some(pass) = prompter.secret(prompt).await? else {
                        break;
                    };
                    match keys::load_secret_key(path, Some(&pass)) {
                        Ok(k) => {
                            loaded = Some(k);
                            break;
                        }
                        Err(e) => debug!(error = %e, "passphrase salah"),
                    }
                }
                loaded
            }
            Err(e) => {
                debug!(error = %e, path = %path.display(), "gagal membaca key file");
                None
            }
        };
        if let Some(key) = key {
            let res = handle
                .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), rsa_hash))
                .await?;
            if res.success() {
                info!("auth berhasil dengan key file");
                return Ok(());
            }
            debug!("key file ditolak server");
        }
    }

    match AgentClient::connect_env().await {
        Ok(mut agent) => {
            let identities = agent.request_identities().await.unwrap_or_default();
            debug!(count = identities.len(), "identitas dari ssh-agent");
            for id in identities {
                let public = id.public_key().into_owned();
                match handle
                    .authenticate_publickey_with(user, public, rsa_hash, &mut agent)
                    .await
                {
                    Ok(res) if res.success() => {
                        info!(comment = id.comment(), "auth berhasil lewat ssh-agent");
                        return Ok(());
                    }
                    Ok(_) => {}
                    Err(e) => debug!(error = ?e, "agent gagal menandatangani"),
                }
            }
        }
        Err(e) => debug!(error = %e, "ssh-agent tidak tersedia"),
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
