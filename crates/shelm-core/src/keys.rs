//! Keychain shelm: metadata private key di `keys.toml`. Isi private key
//! disimpan di vault terenkripsi (`key/<id>`), tidak pernah di file ini.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::expand_tilde;
use crate::hosts::{slug, unique_id};

/// Awalan nilai field `key` yang merujuk keychain: `key = "vault:deploy"`.
pub const VAULT_PREFIX: &str = "vault:";

/// Sumber sertifikat OpenSSH untuk login (M42).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CertRef {
    /// Tidak diatur: untuk key file, pakai `<key>-cert.pub` bila ada
    /// (seperti OpenSSH).
    #[default]
    Auto,
    /// Dimatikan (`certificate = ""` / `-` di form).
    Off,
    /// File sertifikat di disk.
    File(PathBuf),
    /// Isi sertifikat dari keychain (`keys.toml`).
    Inline(String),
}

/// Path sertifikat bawaan OpenSSH untuk key file: `<key>-cert.pub`.
pub fn default_cert_path(key: &Path) -> PathBuf {
    let mut s = key.as_os_str().to_owned();
    s.push("-cert.pub");
    s.into()
}

/// Rujukan private key yang dipakai login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyRef {
    /// File di disk (mis. `~/.ssh/id_ed25519`).
    File(PathBuf),
    /// Key di keychain shelm (id di keys.toml).
    Vault(String),
}

impl KeyRef {
    /// Parse nilai field `key` di TOML.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() {
            None
        } else if let Some(id) = s.strip_prefix(VAULT_PREFIX) {
            Some(Self::Vault(id.trim().to_string()))
        } else {
            Some(Self::File(expand_tilde(s)))
        }
    }

    /// Nama entri vault untuk isi private key.
    pub fn vault_entry(id: &str) -> String {
        format!("key/{id}")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyMeta {
    pub name: String,
    /// mis. `ssh-ed25519`.
    pub algorithm: String,
    /// `SHA256:...`
    pub fingerprint: String,
    /// Baris public key OpenSSH (aman dibagikan).
    pub public: String,
    /// Sertifikat OpenSSH untuk key ini (isi `*-cert.pub`, publik), M42.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeysFile {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, KeyMeta>,
}

const HEADER: &str =
    "# shelm keychain. Metadata & public keys only; private keys live in the vault.\n\n";

impl KeysFile {
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(s) => {
                toml::from_str(&s).with_context(|| format!("failed to parse {}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("failed to read {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::persist::save_toml(path, self, HEADER)
    }

    pub fn new_id(&self, name: &str) -> String {
        unique_id(&slug(name), |c| self.keys.contains_key(c))
    }

    /// Cari id key berdasarkan nama tampilan atau id (case-insensitive).
    pub fn find(&self, name: &str) -> Option<String> {
        let n = name.trim();
        self.keys
            .iter()
            .find(|(id, k)| k.name.eq_ignore_ascii_case(n) || id.eq_ignore_ascii_case(n))
            .map(|(id, _)| id.clone())
    }

    pub fn find_fingerprint(&self, fp: &str) -> Option<String> {
        self.keys
            .iter()
            .find(|(_, k)| k.fingerprint == fp)
            .map(|(id, _)| id.clone())
    }

    /// Teks tampilan untuk nilai field `key`.
    pub fn display(&self, raw: &str) -> String {
        match KeyRef::parse(raw) {
            Some(KeyRef::Vault(id)) => self.keys.get(&id).map(|k| k.name.clone()).unwrap_or(id),
            _ => raw.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_ref_parse() {
        assert_eq!(
            KeyRef::parse("vault:deploy"),
            Some(KeyRef::Vault("deploy".into()))
        );
        assert_eq!(KeyRef::parse("/k/id"), Some(KeyRef::File("/k/id".into())));
        assert_eq!(KeyRef::parse("  "), None);
        assert_eq!(KeyRef::vault_entry("x"), "key/x");
    }

    #[test]
    fn find_and_display() {
        let mut f = KeysFile::default();
        f.keys.insert(
            "deploy".into(),
            KeyMeta {
                name: "Deploy Key".into(),
                fingerprint: "SHA256:abc".into(),
                ..Default::default()
            },
        );
        assert_eq!(f.find("deploy key").as_deref(), Some("deploy"));
        assert_eq!(f.find_fingerprint("SHA256:abc").as_deref(), Some("deploy"));
        assert_eq!(f.display("vault:deploy"), "Deploy Key");
        assert_eq!(f.display("~/.ssh/x"), "~/.ssh/x");
        assert_eq!(f.new_id("Deploy Key"), "deploy-key");
    }
}
