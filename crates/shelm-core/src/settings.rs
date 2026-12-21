//! `settings.toml`: setelan umum aplikasi (M22).

use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsFile {
    /// Cek versi baru otomatis, maksimal sekali sehari.
    pub update_check: bool,
    /// Maksimum host yang menjalankan snippet bersamaan (M24).
    pub snippet_parallel: usize,
}

/// Default `snippet_parallel`.
pub const SNIPPET_PARALLEL: usize = 8;

impl Default for SettingsFile {
    fn default() -> Self {
        Self {
            update_check: true,
            snippet_parallel: SNIPPET_PARALLEL,
        }
    }
}

const HEADER: &str = "# shelm settings.\n\
# update_check: check GitHub for a new version while shelm runs, at most\n\
# once a day (true / false). Toggle with a in the update dialog (U or ^a U).\n\
# snippet_parallel: how many hosts run a multi-host snippet at once\n\
# (1-64, default 8; 0 counts as 1).\n\n";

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

    /// `snippet_parallel` yang aman dipakai: 0 dianggap 1, maksimal 64.
    pub fn snippet_parallel(&self) -> usize {
        self.snippet_parallel.clamp(1, 64)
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
            ..Default::default()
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

    #[test]
    fn snippet_parallel_default_and_clamp() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.toml");
        // File lama tanpa field: default 8.
        std::fs::write(&p, "update_check = true\n").unwrap();
        let s = SettingsFile::load(&p).unwrap();
        assert_eq!(s.snippet_parallel(), SNIPPET_PARALLEL);
        std::fs::write(&p, "snippet_parallel = 0\n").unwrap();
        assert_eq!(SettingsFile::load(&p).unwrap().snippet_parallel(), 1);
        std::fs::write(&p, "snippet_parallel = 500\n").unwrap();
        assert_eq!(SettingsFile::load(&p).unwrap().snippet_parallel(), 64);
        std::fs::write(&p, "snippet_parallel = 3\n").unwrap();
        assert_eq!(SettingsFile::load(&p).unwrap().snippet_parallel(), 3);
    }
}
