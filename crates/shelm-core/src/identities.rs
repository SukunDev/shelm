//! `identities.toml`: user + key yang bisa dipakai ulang di banyak host.
//! Password identity disimpan di vault (`identity/<id>/password`).

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::hosts::{slug, unique_id};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Identity {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IdentitiesFile {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub identities: BTreeMap<String, Identity>,
}

const HEADER: &str =
    "# Identitas shelm: user + key yang dipakai ulang. Password disimpan di vault.\n\n";

impl IdentitiesFile {
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(s) => {
                toml::from_str(&s).with_context(|| format!("format {} tidak valid", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("gagal membaca {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::persist::save_toml(path, self, HEADER)
    }

    pub fn get(&self, id: &str) -> Option<&Identity> {
        self.identities.get(id)
    }

    /// Nama tampilan (fallback ke id).
    pub fn display<'a>(&'a self, id: &'a str) -> &'a str {
        self.identities
            .get(id)
            .map(|i| i.name.as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or(id)
    }

    /// Cari id berdasarkan nama tampilan atau id (case-insensitive).
    pub fn find(&self, name: &str) -> Option<String> {
        let name = name.trim();
        self.identities
            .iter()
            .find(|(id, i)| i.name.eq_ignore_ascii_case(name) || id.eq_ignore_ascii_case(name))
            .map(|(id, _)| id.clone())
    }

    pub fn new_id(&self, name: &str) -> String {
        unique_id(&slug(name), |c| self.identities.contains_key(c))
    }
}
