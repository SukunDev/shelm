//! Kapan terakhir connect ke tiap host, untuk kartu host dan urutan
//! "terakhir dipakai". Disimpan di `~/.local/state/shelm/recent.json`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecentFile {
    /// Id host → waktu connect terakhir (detik sejak UNIX epoch).
    #[serde(default)]
    pub hosts: BTreeMap<String, u64>,
}

impl RecentFile {
    /// File yang tidak ada atau rusak menghasilkan data kosong.
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let body = serde_json::to_vec_pretty(self)?;
        crate::persist::write_private_atomic(path, &[&body]).context("failed to save recent.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("recent.json");
        assert!(RecentFile::load(&p).hosts.is_empty());
        let mut r = RecentFile::default();
        r.hosts.insert("web".into(), 1700000000);
        r.save(&p).unwrap();
        assert_eq!(RecentFile::load(&p).hosts["web"], 1700000000);
        std::fs::write(&p, "[").unwrap();
        assert!(RecentFile::load(&p).hosts.is_empty());
    }
}
