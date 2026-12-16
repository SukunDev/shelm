//! Membuat dan mengimpor private key untuk keychain shelm.

use anyhow::{Result, anyhow};
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::ssh_key::{HashAlg, LineEnding, PrivateKey};
use shelm_core::KeyMeta;
use zeroize::Zeroizing;

/// Private key siap disimpan: isi OpenSSH (tanpa passphrase, karena vault
/// sudah terenkripsi) dan metadata publiknya.
pub struct KeyMaterial {
    pub private_openssh: Zeroizing<String>,
    pub meta: KeyMeta,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ImportError {
    NeedPassphrase,
    WrongPassphrase,
    Invalid(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NeedPassphrase => write!(f, "key is passphrase-protected"),
            Self::WrongPassphrase => write!(f, "wrong passphrase"),
            Self::Invalid(e) => write!(f, "invalid private key: {e}"),
        }
    }
}

fn material(key: &PrivateKey, name: &str) -> Result<KeyMaterial> {
    let mut key = key.clone();
    key.set_comment(name);
    let private_openssh = key
        .to_openssh(LineEnding::LF)
        .map_err(|e| anyhow!("failed to encode key: {e}"))?;
    let public = key
        .public_key()
        .to_openssh()
        .map_err(|e| anyhow!("failed to encode public key: {e}"))?;
    Ok(KeyMaterial {
        private_openssh,
        meta: KeyMeta {
            name: name.to_string(),
            algorithm: key.algorithm().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
            public,
        },
    })
}

/// Buat key ed25519 baru.
pub fn generate_ed25519(name: &str) -> Result<KeyMaterial> {
    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::fill(seed.as_mut()).map_err(|e| anyhow!("RNG: {e}"))?;
    let key = PrivateKey::from(Ed25519Keypair::from_seed(&seed));
    material(&key, name)
}

/// Impor private key (format OpenSSH/PEM). Key berpassphrase didekripsi lalu
/// disimpan tanpa passphrase (perlindungannya pindah ke vault).
pub fn import(
    text: &str,
    passphrase: Option<&str>,
    name: &str,
) -> Result<KeyMaterial, ImportError> {
    let key = match russh::keys::decode_secret_key(text, passphrase) {
        Ok(k) => k,
        Err(russh::keys::Error::KeyIsEncrypted) => {
            return Err(if passphrase.is_some() {
                ImportError::WrongPassphrase
            } else {
                ImportError::NeedPassphrase
            });
        }
        Err(e) if passphrase.is_some() => {
            let msg = e.to_string();
            return Err(
                if msg.to_lowercase().contains("decrypt") || msg.to_lowercase().contains("crypto") {
                    ImportError::WrongPassphrase
                } else {
                    ImportError::Invalid(msg)
                },
            );
        }
        Err(e) => return Err(ImportError::Invalid(e.to_string())),
    };
    material(&key, name).map_err(|e| ImportError::Invalid(e.to_string()))
}

/// Baca private key yang tersimpan di vault.
pub fn parse_private(text: &str) -> Result<PrivateKey> {
    russh::keys::decode_secret_key(text, None)
        .map_err(|e| anyhow!("key in vault is corrupted: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_and_reimport() {
        let m = generate_ed25519("Deploy").unwrap();
        assert_eq!(m.meta.algorithm, "ssh-ed25519");
        assert!(m.meta.fingerprint.starts_with("SHA256:"));
        assert!(m.meta.public.starts_with("ssh-ed25519 ") && m.meta.public.ends_with(" Deploy"));
        assert!(m.private_openssh.contains("BEGIN OPENSSH PRIVATE KEY"));
        let again = import(&m.private_openssh, None, "Lagi").unwrap();
        assert_eq!(again.meta.fingerprint, m.meta.fingerprint);
        assert!(parse_private(&again.private_openssh).is_ok());
        // Dua key acak berbeda.
        assert_ne!(
            generate_ed25519("x").unwrap().meta.fingerprint,
            m.meta.fingerprint
        );
    }

    #[test]
    fn encrypted_key_needs_passphrase() {
        let dir = std::env::temp_dir().join(format!("shelm-keytest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("k");
        let ok = std::process::Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "rahasia", "-f"])
            .arg(&path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            return; // ssh-keygen tidak tersedia
        }
        let enc = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            import(&enc, None, "k").err(),
            Some(ImportError::NeedPassphrase)
        );
        assert!(import(&enc, Some("salah"), "k").is_err());
        let ok = import(&enc, Some("rahasia"), "k").unwrap();
        assert!(
            import(&ok.private_openssh, None, "k").is_ok(),
            "hasil impor harus tanpa passphrase"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn garbage_rejected() {
        assert!(matches!(
            import("bukan key", None, "k").err(),
            Some(ImportError::Invalid(_))
        ));
    }
}
