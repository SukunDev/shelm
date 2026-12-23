use std::path::PathBuf;

use anyhow::{Context, Result};

/// Lokasi file shelm (Linux: XDG; Windows: %APPDATA%).
#[derive(Debug, Clone)]
pub struct Paths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub state_dir: PathBuf,
}

impl Paths {
    pub fn discover() -> Result<Self> {
        let dirs = directories::ProjectDirs::from("", "", "shelm")
            .context("could not determine home directory")?;
        let state_dir = dirs
            .state_dir()
            .map(PathBuf::from)
            .unwrap_or_else(|| dirs.data_local_dir().join("state"));
        Ok(Self {
            config_dir: dirs.config_dir().to_path_buf(),
            data_dir: dirs.data_dir().to_path_buf(),
            state_dir,
        })
    }

    pub fn hosts_file(&self) -> PathBuf {
        self.config_dir.join("hosts.toml")
    }

    /// known_hosts milik shelm. `~/.ssh/known_hosts` tidak dibaca.
    pub fn known_hosts(&self) -> PathBuf {
        self.data_dir.join("known_hosts")
    }

    pub fn identities_file(&self) -> PathBuf {
        self.config_dir.join("identities.toml")
    }

    pub fn forwards_file(&self) -> PathBuf {
        self.config_dir.join("forwards.toml")
    }

    pub fn snippets_file(&self) -> PathBuf {
        self.config_dir.join("snippets.toml")
    }

    /// Setelan umum (M22).
    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("settings.toml")
    }

    /// Hasil pengecekan update terakhir (M22).
    pub fn update_file(&self) -> PathBuf {
        self.state_dir.join("update.json")
    }

    /// Workspace template (M21): config, bisa diedit tangan.
    pub fn workspaces_file(&self) -> PathBuf {
        self.config_dir.join("workspaces.toml")
    }

    pub fn keys_file(&self) -> PathBuf {
        self.config_dir.join("keys.toml")
    }

    pub fn vault_file(&self) -> PathBuf {
        self.data_dir.join("vault.shelm")
    }

    /// Cache specs VPS per host (state, bukan config).
    pub fn specs_file(&self) -> PathBuf {
        self.state_dir.join("specs.json")
    }

    /// Waktu connect terakhir per host.
    /// Riwayat monitoring per host (M47).
    pub fn metrics_dir(&self) -> PathBuf {
        self.recent_file().with_file_name("metrics")
    }

    /// Riwayat koneksi (M46).
    pub fn history_file(&self) -> PathBuf {
        self.recent_file().with_file_name("history.jsonl")
    }

    pub fn recent_file(&self) -> PathBuf {
        self.state_dir.join("recent.json")
    }

    /// Nilai variabel snippet terakhir (isian awal form variabel).
    pub fn snippet_vars_file(&self) -> PathBuf {
        self.state_dir.join("snippet-vars.json")
    }

    /// Snapshot sesi terakhir untuk dipulihkan saat shelm dibuka.
    pub fn session_file(&self) -> PathBuf {
        self.state_dir.join("session.json")
    }

    /// Hasil snippet multi-host yang disimpan (M19).
    pub fn snippet_runs_dir(&self) -> PathBuf {
        self.state_dir.join("snippet-runs")
    }

    /// Session log terminal (M17), satu folder per host.
    pub fn session_logs_dir(&self) -> PathBuf {
        self.state_dir.join("logs")
    }

    pub fn log_dir(&self) -> PathBuf {
        self.state_dir.clone()
    }
}
