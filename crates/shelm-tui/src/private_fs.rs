//! File dan folder privat untuk output yang bisa berisi data sensitif
//! (session log, hasil snippet): folder 0700, file 0600, nama tidak bentrok.

use std::fs::File;
use std::path::{Path, PathBuf};

use crate::sftp_ui::utc_parts;

/// "2026-12-18 14:03:22" (UTC).
pub fn stamp(secs: u64) -> String {
    let (y, m, d, hh, mm, ss) = utc_parts(secs);
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
}

/// "2026-12-18_14-03-22Z", aman untuk nama file.
pub fn file_stamp(secs: u64) -> String {
    let (y, m, d, hh, mm, ss) = utc_parts(secs);
    format!("{y:04}-{m:02}-{d:02}_{hh:02}-{mm:02}-{ss:02}Z")
}

/// Nama folder / file yang aman dari teks bebas.
pub fn safe_name(id: &str) -> String {
    let s: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    match s.trim_matches('.') {
        "" => "unnamed".into(),
        t => t.to_string(),
    }
}

#[cfg(unix)]
fn create_private(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn create_private(path: &Path) -> std::io::Result<File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

#[cfg(unix)]
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// Buat file baru `<dir>/<base>.<ext>` (0600, folder 0700). Bila nama sudah
/// ada, diberi akhiran `-2`, `-3`, ….
pub fn create_unique(dir: &Path, base: &str, ext: &str) -> std::io::Result<(File, PathBuf)> {
    create_private_dir(dir)?;
    let mut path = dir.join(format!("{base}.{ext}"));
    let mut n = 1;
    loop {
        match create_private(&path) {
            Ok(f) => return Ok((f, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 100 => {
                n += 1;
                path = dir.join(format!("{base}-{n}.{ext}"));
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_stamps() {
        assert_eq!(safe_name("web/../prod"), "web_.._prod");
        assert_eq!(safe_name(".."), "unnamed");
        assert_eq!(stamp(1_766_000_000), "2025-12-17 19:33:20");
        assert_eq!(file_stamp(1_766_000_000), "2025-12-17_19-33-20Z");
    }

    #[cfg(unix)]
    #[test]
    fn unique_private_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("runs");
        let (_, a) = create_unique(&sub, "x", "txt").unwrap();
        let (_, b) = create_unique(&sub, "x", "txt").unwrap();
        assert_eq!(a.file_name().unwrap(), "x.txt");
        assert_eq!(b.file_name().unwrap(), "x-2.txt");
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&a), 0o600);
        assert_eq!(mode(&sub), 0o700);
    }
}
