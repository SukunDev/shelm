//! Core model shelm: lokasi file, daftar host (`hosts.toml`) dengan pewarisan
//! setting dari group, identitas, keychain, vault, forward, snippet, dan
//! parser `~/.ssh/config` untuk impor eksplisit.

pub mod cleanup;
pub mod color;
pub mod forwards;
pub mod hosts;
pub mod identities;
pub mod keys;
pub mod paths;
pub mod persist;
pub mod recent;
pub mod settings;
pub mod snippets;
pub mod specs;
pub mod ssh_config;
pub mod update;
pub mod vault;
pub mod workspaces;

pub use color::{HostColor, NamedColor};
pub use forwards::{Forward, ForwardKind, ForwardsFile};
pub use hosts::{Defaults, Group, Host, HostsFile};
pub use identities::{IdentitiesFile, Identity};
pub use keys::{KeyMeta, KeyRef, KeysFile};
pub use paths::Paths;
pub use recent::RecentFile;
pub use settings::{KeySpec, KeysConfig, SettingsFile};
pub use snippets::{Snippet, SnippetVarsFile, SnippetsFile, Var};
pub use specs::{HostSpecs, SpecsFile};
pub use vault::Vault;
pub use workspaces::{Workspace, WorkspacesFile, WsPane, WsTab};

use std::path::PathBuf;

/// Target koneksi SSH hasil resolusi pewarisan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostTarget {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// Private key untuk login (file atau keychain).
    pub key: Option<KeyRef>,
    pub startup: Option<String>,
    /// Identity yang berlaku (id), bila ada.
    pub identity: Option<String>,
    /// Awalan nama entri vault untuk host ini, mis. `host/web-prod`.
    pub vault_scope: Option<String>,
    /// Jump host berurutan dari hop pertama (paling dekat dengan kita).
    pub jumps: Vec<HostTarget>,
    /// Sesi terminal otomatis direkam ke file log sejak connect.
    pub log: bool,
    /// Warna aksen host (M25); `None` = tanpa warna.
    pub color: Option<HostColor>,
}

impl HostTarget {
    /// Nama entri vault untuk password login.
    pub fn password_key(&self) -> Option<String> {
        self.vault_scope.as_ref().map(|s| format!("{s}/password"))
    }
}

/// Ekspansi `~/` di awal path.
pub fn expand_tilde(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => directories::BaseDirs::new()
            .map(|d| d.home_dir().join(rest))
            .unwrap_or_else(|| PathBuf::from(path)),
        None => PathBuf::from(path),
    }
}

/// User lokal saat ini, dipakai bila host tidak menyebut user.
pub fn local_user() -> String {
    std::env::var("USER").unwrap_or_else(|_| "root".into())
}
