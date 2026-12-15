//! `snippets.toml`: perintah / script tersimpan.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::hosts::{slug, unique_id};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snippet {
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Script shell; boleh beberapa baris.
    pub script: String,
    /// Target default untuk "jalankan di banyak host" (id host / alias ssh config).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnippetsFile {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub snippets: BTreeMap<String, Snippet>,
}

const HEADER: &str = "# Snippet shelm. script boleh multi-baris (\"\"\"...\"\"\").\n\n";

impl SnippetsFile {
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

    pub fn new_id(&self, name: &str) -> String {
        unique_id(&slug(name), |c| self.snippets.contains_key(c))
    }
}

impl Snippet {
    /// Teks untuk ditempel ke terminal: baris-baris dipisah CR, tanpa CR akhir.
    pub fn as_typed(&self) -> String {
        self.script
            .trim_end_matches(['\n', '\r'])
            .replace("\r\n", "\n")
            .replace('\n', "\r")
    }

    /// Ringkasan satu baris untuk daftar.
    pub fn preview(&self) -> String {
        let first = self
            .script
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        let more = self.script.trim().lines().count() > 1;
        if more {
            format!("{first} …")
        } else {
            first.to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_typed_and_preview() {
        let f: SnippetsFile = toml::from_str(
            r#"
[snippets.update]
name = "Update sistem"
tags = ["maintenance"]
script = """
sudo apt update
sudo apt -y upgrade
"""
hosts = ["web-prod"]

[snippets.disk]
name = "Cek disk"
script = "df -h /"
"#,
        )
        .unwrap();
        let u = &f.snippets["update"];
        assert_eq!(u.as_typed(), "sudo apt update\rsudo apt -y upgrade");
        assert_eq!(u.preview(), "sudo apt update …");
        assert_eq!(f.snippets["disk"].preview(), "df -h /");
        assert_eq!(f.new_id("Cek disk"), "cek-disk");
    }
}
