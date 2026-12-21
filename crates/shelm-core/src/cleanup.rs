//! Hapus otomatis file lama buatan shelm (M29): session log dan hasil snippet
//! yang disimpan, berdasarkan umur (mtime).

use std::path::Path;
use std::time::{Duration, SystemTime};

/// Ringkasan satu kali pembersihan.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Pruned {
    pub files: usize,
    pub bytes: u64,
}

impl std::ops::AddAssign for Pruned {
    fn add_assign(&mut self, o: Self) {
        self.files += o.files;
        self.bytes += o.bytes;
    }
}

/// Hapus file berakhiran `.ext` di `dir` (dan satu tingkat subfolder) yang
/// terakhir diubah sebelum `now - max_age`. Subfolder yang jadi kosong ikut
/// dihapus; `dir` sendiri tidak. Symlink dan file lain dibiarkan. Folder yang
/// tidak ada bukan error; file yang gagal dihapus dilewati.
pub fn prune_old(dir: &Path, ext: &str, max_age: Duration, now: SystemTime) -> Pruned {
    let Some(cutoff) = now.checked_sub(max_age) else {
        return Pruned::default();
    };
    let mut out = Pruned::default();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        let path = entry.path();
        if ft.is_dir() {
            if let Ok(sub) = std::fs::read_dir(&path) {
                for e in sub.flatten() {
                    out += prune_file(&e, ext, cutoff);
                }
            }
            // Gagal bila masih ada isinya; memang itu maksudnya.
            let _ = std::fs::remove_dir(&path);
        } else {
            out += prune_file(&entry, ext, cutoff);
        }
    }
    out
}

fn prune_file(e: &std::fs::DirEntry, ext: &str, cutoff: SystemTime) -> Pruned {
    let path = e.path();
    let Ok(meta) = e.metadata() else {
        return Pruned::default();
    };
    // `DirEntry::metadata` tidak mengikuti symlink: hanya file biasa.
    if !meta.is_file() || path.extension().and_then(|x| x.to_str()) != Some(ext) {
        return Pruned::default();
    }
    match meta.modified() {
        Ok(m) if m < cutoff && std::fs::remove_file(&path).is_ok() => Pruned {
            files: 1,
            bytes: meta.len(),
        },
        _ => Pruned::default(),
    }
}

/// Saat start: bila `shelm.log` lebih besar dari `max_bytes`, pindahkan ke
/// `shelm.log.old` (menimpa yang lama), agar log tidak tumbuh tanpa batas.
pub fn rotate_if_big(path: &Path, max_bytes: u64) -> std::io::Result<bool> {
    match std::fs::metadata(path) {
        Ok(m) if m.len() > max_bytes => {
            let mut old = path.as_os_str().to_owned();
            old.push(".old");
            std::fs::rename(path, old)?;
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Duration = Duration::from_secs(86_400);

    fn touch(p: &Path, age: Duration) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"isi").unwrap();
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - age).unwrap();
    }

    #[test]
    fn prunes_only_old_files_with_ext() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        touch(&root.join("web/old.log"), DAY * 40);
        touch(&root.join("web/new.log"), DAY);
        touch(&root.join("db/old.log"), DAY * 40);
        touch(&root.join("db/notes.txt"), DAY * 40);
        touch(&root.join("gone/old.log"), DAY * 40);
        touch(&root.join("top.log"), DAY * 40);
        let r = prune_old(root, "log", DAY * 30, SystemTime::now());
        assert_eq!(
            r,
            Pruned {
                files: 4,
                bytes: 12
            }
        );
        assert!(root.join("web/new.log").exists());
        assert!(!root.join("web/old.log").exists());
        assert!(root.join("db/notes.txt").exists());
        // Subfolder kosong dihapus, folder akar tetap.
        assert!(!root.join("gone").exists());
        assert!(root.exists());
    }

    #[test]
    fn missing_dir_is_fine() {
        let d = tempfile::tempdir().unwrap();
        let r = prune_old(&d.path().join("nope"), "log", DAY, SystemTime::now());
        assert_eq!(r, Pruned::default());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("keep.log");
        touch(&target, DAY * 40);
        let logs = d.path().join("logs");
        std::fs::create_dir(&logs).unwrap();
        std::os::unix::fs::symlink(&target, logs.join("link.log")).unwrap();
        prune_old(&logs, "log", DAY, SystemTime::now());
        assert!(target.exists());
        assert!(logs.join("link.log").symlink_metadata().is_ok());
    }

    #[test]
    fn rotate_moves_big_log() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("shelm.log");
        std::fs::write(&p, vec![b'x'; 100]).unwrap();
        assert!(!rotate_if_big(&p, 1000).unwrap());
        assert!(rotate_if_big(&p, 50).unwrap());
        assert!(!p.exists());
        assert_eq!(
            std::fs::read(d.path().join("shelm.log.old")).unwrap().len(),
            100
        );
        assert!(!rotate_if_big(&p, 50).unwrap());
    }
}
