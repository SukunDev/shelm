//! `settings.toml`: setelan umum aplikasi (M22).

use std::collections::BTreeMap;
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
    /// Umur maksimum (hari) session log dan hasil snippet sebelum dihapus
    /// otomatis saat shelm dibuka; 0 = simpan selamanya (M29).
    pub log_retention_days: u32,
    /// Isi aplikasi layar penuh di session log (M38).
    pub log_fullscreen: LogFullscreen,
    /// Simpan kunci vault di keyring OS (Secret Service), M43. Opt-in.
    pub vault_keyring: bool,
    /// Pola perintah berisiko untuk konfirmasi snippet (M48). Tidak diisi =
    /// daftar bawaan; `[]` = tanpa konfirmasi.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risky_commands: Option<Vec<String>>,
    /// Preset warna antarmuka (M50): `default`, `light`, `high-contrast`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Warna aksen global (nama atau `#rrggbb`), menggantikan aksen preset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// Panel samping (M60): `auto`, `full`, `compact`, `hidden`. Teks, bukan
    /// enum, agar nilai salah tidak menggagalkan seluruh file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<String>,
    /// Tombol yang diubah user (M27). Hanya menyimpan teks; diparse di TUI.
    #[serde(skip_serializing_if = "KeysConfig::is_empty")]
    pub keys: KeysConfig,
}

/// Bagian `[keys]`: prefix dan tombol per tempat. Nilai tiap aksi boleh satu
/// tombol (`"N"`) atau daftar (`["v", "|"]`); daftar kosong = tanpa tombol.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeysConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Perintah setelah prefix (berlaku di sesi dan daftar host).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub session: BTreeMap<String, KeySpec>,
    /// Tombol langsung di daftar host.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub hosts: BTreeMap<String, KeySpec>,
}

impl KeysConfig {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum KeySpec {
    One(String),
    Many(Vec<String>),
}

impl KeySpec {
    pub fn keys(&self) -> Vec<&str> {
        match self {
            KeySpec::One(k) => vec![k.as_str()],
            KeySpec::Many(v) => v.iter().map(String::as_str).collect(),
        }
    }
}

/// Rekaman aplikasi layar penuh (vim, htop) di session log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFullscreen {
    /// Tulis layar terakhir aplikasi saat ditutup.
    #[default]
    Last,
    /// Hanya satu baris penanda.
    Off,
}

/// Default `log_retention_days`.
pub const LOG_RETENTION_DAYS: u32 = 90;

/// Default `snippet_parallel`.
pub const SNIPPET_PARALLEL: usize = 8;

impl Default for SettingsFile {
    fn default() -> Self {
        Self {
            update_check: true,
            snippet_parallel: SNIPPET_PARALLEL,
            log_retention_days: LOG_RETENTION_DAYS,
            log_fullscreen: LogFullscreen::default(),
            vault_keyring: false,
            risky_commands: None,
            theme: None,
            accent: None,
            sidebar: None,
            keys: KeysConfig::default(),
        }
    }
}

const HEADER: &str = "# shelm settings.\n\
# update_check: check GitHub for a new version while shelm runs, at most\n\
# once a day (true / false). Toggle with \"a\" in the update dialog.\n\
# snippet_parallel: how many hosts run a multi-host snippet at once\n\
# (1-64, default 8; 0 counts as 1).\n\
# log_retention_days: when shelm starts, delete session logs and saved\n\
# snippet results older than this many days (default 90; 0 never deletes).\n\
# log_fullscreen: \"last\" (default) also saves the last screen of\n\
# full-screen apps (vim, htop) to the session log when they close; \"off\"\n\
# writes only the marker line.\n\
# vault_keyring: true stores the vault key (not the master password) in the\n\
# system keyring (GNOME Keyring, KWallet) so shelm unlocks the vault without\n\
# asking. Turn it on or off from the command palette (: then \"keyring\").\n\
# risky_commands: shelm asks before running a snippet that contains one of\n\
# these (whole words, any case). Unset uses the built-in list (rm -rf,\n\
# reboot, mkfs…); your own list replaces it, e.g. [\"rm -rf\", \"reboot\",\n\
# \"terraform destroy\"]. [] turns the check off.\n\
# theme: \"default\", \"light\" (for light terminal backgrounds) or\n\
# \"high-contrast\". Switch it from the command palette (: then \"theme\").\n\
# accent: replaces the theme's accent color. A color name (blue, magenta,\n\
# light-green…) or #rrggbb (needs a true-color terminal).\n\
# sidebar: \"auto\" (default) is full from 110 columns, compact from 64 and\n\
# hidden below that; \"full\", \"compact\" or \"hidden\" keeps one form. ^a B\n\
# changes it until shelm closes.\n\
# [keys]: prefix = \"C-b\" (Ctrl or Alt plus a key). [keys.session]: keys\n\
# after the prefix, e.g. zoom = \"z\". [keys.hosts]: keys on the host list,\n\
# e.g. new-host = [\"n\", \"N\"]. An empty list [] means no key.\n\
# Run `shelm keys` to list every action and its default keys.\n\n";

impl SettingsFile {
    /// Baca setelan. Pesan error lapisan teratas ringkas (untuk flash di UI);
    /// rinciannya ada di rantai error (`{e:#}`, untuk shelm.log).
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(s) => toml::from_str(&s).map_err(|e| {
                let msg = match e.span() {
                    Some(span) => format!(
                        "invalid TOML at line {}",
                        s[..span.start.min(s.len())].matches('\n').count() + 1
                    ),
                    None => "invalid TOML".to_string(),
                };
                anyhow::Error::new(e)
                    .context(format!("{}", path.display()))
                    .context(msg)
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e)
                .with_context(|| format!("{}", path.display()))
                .context("can't read file"),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::persist::save_toml(path, self, HEADER)
    }

    /// Umur maksimum log, `None` bila disimpan selamanya.
    pub fn log_retention(&self) -> Option<std::time::Duration> {
        (self.log_retention_days > 0)
            .then(|| std::time::Duration::from_secs(u64::from(self.log_retention_days) * 86_400))
    }

    /// `snippet_parallel` yang aman dipakai: 0 dianggap 1, maksimal 64.
    /// Pola perintah berisiko yang berlaku (M48).
    pub fn risky_patterns(&self) -> Vec<String> {
        match &self.risky_commands {
            Some(v) => v.clone(),
            None => crate::snippets::DEFAULT_RISKY
                .iter()
                .map(|s| s.to_string())
                .collect(),
        }
    }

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

    /// `[keys]` harus ikut tersimpan ulang, termasuk komentarnya; tanpa ini
    /// `persist::merge` menghapus bagian yang tidak diserialisasi.
    #[test]
    fn keys_roundtrip_keeps_section_and_comments() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.toml");
        let text = "update_check = true\n\n# tombol saya\n[keys]\nprefix = \"C-b\" # seperti tmux\n\n[keys.session]\nsplit-vertical = [\"|\", \"v\"]\n\n[keys.hosts]\nnew-host = \"N\"\n";
        std::fs::write(&p, text).unwrap();
        let mut s = SettingsFile::load(&p).unwrap();
        assert_eq!(s.keys.prefix.as_deref(), Some("C-b"));
        assert_eq!(s.keys.session["split-vertical"].keys(), ["|", "v"]);
        assert_eq!(s.keys.hosts["new-host"].keys(), ["N"]);
        // Menyimpan setelan lain (mis. `a` di dialog update) tidak menyentuh [keys].
        s.update_check = false;
        s.save(&p).unwrap();
        let out = std::fs::read_to_string(&p).unwrap();
        assert!(out.contains("# tombol saya"), "{out}");
        assert!(out.contains("prefix = \"C-b\" # seperti tmux"), "{out}");
        assert!(out.contains("new-host = \"N\""), "{out}");
        assert_eq!(SettingsFile::load(&p).unwrap().keys, s.keys);
    }

    #[test]
    fn parse_error_is_short_with_line() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.toml");
        std::fs::write(&p, "update_check = true\n[keys]\nprefix = \n").unwrap();
        let e = SettingsFile::load(&p).unwrap_err();
        assert_eq!(e.to_string(), "invalid TOML at line 3");
        assert!(format!("{e:#}").contains("settings.toml"), "{e:#}");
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

    #[test]
    fn log_fullscreen_default_and_parse() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.toml");
        std::fs::write(&p, "update_check = true\n").unwrap();
        assert_eq!(
            SettingsFile::load(&p).unwrap().log_fullscreen,
            LogFullscreen::Last
        );
        std::fs::write(&p, "log_fullscreen = \"off\"\n").unwrap();
        assert_eq!(
            SettingsFile::load(&p).unwrap().log_fullscreen,
            LogFullscreen::Off
        );
        assert!(SettingsFile::load(&p).unwrap().save(&p).is_ok());
        assert!(
            std::fs::read_to_string(&p)
                .unwrap()
                .contains("log_fullscreen = \"off\"")
        );
    }

    #[test]
    fn log_retention_default_and_off() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.toml");
        std::fs::write(&p, "update_check = true\n").unwrap();
        let s = SettingsFile::load(&p).unwrap();
        assert_eq!(s.log_retention_days, LOG_RETENTION_DAYS);
        assert_eq!(s.log_retention().unwrap().as_secs(), 90 * 86_400);
        std::fs::write(&p, "log_retention_days = 0\n").unwrap();
        assert_eq!(SettingsFile::load(&p).unwrap().log_retention(), None);
    }
}
