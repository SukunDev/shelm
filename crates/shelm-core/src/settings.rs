//! `settings.toml`: setelan umum aplikasi (M22).

use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsFile {
    /// Cek versi baru otomatis, maksimal sekali sehari.
    pub update_check: bool,
}

impl Default for SettingsFile {
    fn default() -> Self {
        Self { update_check: true }
    }
}

const HEADER: &str = "# shelm settings.\n\
# update_check: check GitHub for a new version while shelm runs, at most\n\
# once a day (true / false). Toggle with a in the update dialog (U or ^a U).\n\n";

impl SettingsFile {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.toml");
        assert!(SettingsFile::load(&p).unwrap().update_check);
        SettingsFile {
            update_check: false,
        }
        .save(&p)
        .unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("# shelm settings."), "{text}");
        assert!(text.contains("update_check = false"), "{text}");
        assert!(!SettingsFile::load(&p).unwrap().update_check);
        // File kosong / kunci tidak dikenal tetap terbaca dengan default.
        std::fs::write(&p, "other = 1\n").unwrap();
        assert!(SettingsFile::load(&p).unwrap().update_check);
    }
}
