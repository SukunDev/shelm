//! Penyimpanan TOML yang mempertahankan komentar & format buatan user.
//!
//! Nilai baru diserialisasi, lalu digabung secara rekursif ke dokumen lama:
//! entri/field yang nilainya tidak berubah dibiarkan apa adanya (termasuk
//! komentarnya), yang berubah diganti, yang hilang dihapus.

use std::path::Path;

use anyhow::{Context, Result};
use serde::Serialize;
use toml_edit::{DocumentMut, Item, Table};

/// Nilai semantik sebuah item, untuk membandingkan tanpa memedulikan format.
fn semantic(item: &Item) -> Option<toml::Value> {
    let mut doc = DocumentMut::new();
    doc.insert("v", item.clone());
    let parsed: toml::Table = doc.to_string().parse().ok()?;
    parsed.get("v").cloned()
}

fn merge_table(old: &mut Table, new: &Table) {
    let stale: Vec<String> = old
        .iter()
        .map(|(k, _)| k.to_string())
        .filter(|k| !new.contains_key(k))
        .collect();
    for k in stale {
        old.remove(&k);
    }
    for (k, new_item) in new.iter() {
        match (old.get_mut(k), new_item) {
            (Some(Item::Table(o)), Item::Table(n)) => merge_table(o, n),
            (Some(o), n) if semantic(o) == semantic(n) => {}
            _ => {
                old.insert(k, new_item.clone());
            }
        }
    }
}

/// Gabungkan TOML baru ke sumber lama. Bila sumber lama tidak bisa diparse,
/// hasilnya TOML baru apa adanya.
pub fn merge(old_src: &str, new_src: &str) -> Result<String> {
    let new: DocumentMut = new_src.parse().context("TOML baru tidak valid")?;
    let Ok(mut doc) = old_src.parse::<DocumentMut>() else {
        return Ok(new.to_string());
    };
    merge_table(doc.as_table_mut(), new.as_table());
    Ok(doc.to_string())
}

/// Serialisasi `value` dan tulis atomik ke `path`, mempertahankan komentar.
/// `header` hanya dipakai saat file belum ada.
pub fn save_toml<T: Serialize>(path: &Path, value: &T, header: &str) -> Result<()> {
    let new_src = toml::to_string(value)?;
    let body = match std::fs::read_to_string(path) {
        Ok(old) => merge(&old, &new_src)?,
        Err(_) => format!("{header}{new_src}"),
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Tulis `parts` ke `path` secara atomik (file `.tmp` lalu `rename`) dengan
/// permission 0600. Dipakai untuk data yang bisa sensitif (vault, snapshot).
pub fn write_private_atomic(path: &Path, parts: &[&[u8]]) -> Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    {
        let mut f = open_private(&tmp)?;
        for p in parts {
            f.write_all(p)?;
        }
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(unix)]
fn open_private(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_private(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::create(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = r#"# File milik saya — jangan dihapus
[defaults]
user = "root" # user bawaan

# Server produksi
[hosts.web]
name = "Web"
address = "10.0.0.1"   # IP lama
port = 22

[hosts.db]
name = "DB"
address = "10.0.0.2"
"#;

    #[test]
    fn keeps_comments_on_unchanged_entries() {
        // web: port berubah; db: dihapus; api: baru.
        let new = r#"
[defaults]
user = "root"

[hosts.web]
name = "Web"
address = "10.0.0.1"
port = 2222

[hosts.api]
name = "API"
address = "10.0.0.3"
"#;
        let out = merge(OLD, new).unwrap();
        assert!(out.contains("# File milik saya"));
        assert!(out.contains("user = \"root\" # user bawaan"));
        assert!(out.contains("# Server produksi"));
        assert!(out.contains("address = \"10.0.0.1\"   # IP lama"));
        assert!(out.contains("port = 2222"));
        assert!(!out.contains("[hosts.db]"));
        assert!(out.contains("[hosts.api]"));
        let reparsed: toml::Table = out.parse().unwrap();
        let expected: toml::Table = new.parse().unwrap();
        assert_eq!(reparsed, expected);
    }

    #[test]
    fn invalid_old_falls_back() {
        let out = merge("ini bukan toml [", "a = 1\n").unwrap();
        assert_eq!(out.trim(), "a = 1");
    }
}
