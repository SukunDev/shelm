//! Core model shelm: lokasi file, daftar host (`hosts.toml`) dengan pewarisan
//! setting dari group, identitas, keychain, vault, forward, snippet, dan
//! parser `~/.ssh/config` untuk impor eksplisit.

pub mod auth;
pub mod cleanup;
pub mod color;
pub mod forwards;
pub mod history;
pub mod hosts;
pub mod identities;
pub mod keys;
pub mod metrics;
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
pub use keys::{CertRef, KeyMeta, KeyRef, KeysFile};
pub use paths::Paths;
pub use recent::RecentFile;
pub use settings::{KeySpec, KeysConfig, LogFullscreen, SettingsFile};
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
    /// Perintah lokal sebagai transport, belum diekspansi (`%h` dst.).
    pub proxy_command: Option<String>,
    /// Urutan metode login (M41); kosong = [`auth::DEFAULT_ORDER`].
    pub auth: Vec<auth::AuthMethod>,
    /// Sertifikat OpenSSH untuk login dengan key (M42).
    pub certificate: keys::CertRef,
    /// Nama host di known_hosts menggantikan alamat (`HostKeyAlias`), M42.
    pub host_key_alias: Option<String>,
}

impl HostTarget {
    /// Proxy command dengan `%h` (host), `%p` (port), `%r` (user), dan `%%`
    /// diganti. Token `%` lain dibiarkan apa adanya.
    pub fn proxy_command_expanded(&self) -> Option<String> {
        let cmd = self.proxy_command.as_deref()?;
        let mut out = String::with_capacity(cmd.len());
        let mut it = cmd.chars();
        while let Some(c) = it.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            match it.next() {
                Some('h') => out.push_str(&self.host),
                Some('p') => out.push_str(&self.port.to_string()),
                Some('r') => out.push_str(&self.user),
                Some('%') => out.push('%'),
                Some(o) => {
                    out.push('%');
                    out.push(o);
                }
                None => out.push('%'),
            }
        }
        Some(out)
    }

    /// Urutan metode login yang dipakai saat connect.
    pub fn auth_order(&self) -> &[auth::AuthMethod] {
        if self.auth.is_empty() {
            &auth::DEFAULT_ORDER
        } else {
            &self.auth
        }
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_command_expansion() {
        let t = HostTarget {
            host: "web.example".into(),
            port: 2222,
            user: "deploy".into(),
            proxy_command: Some("nc -X 5 -x proxy:1080 %h %p # %r 100%% %n %".into()),
            ..Default::default()
        };
        assert_eq!(
            t.proxy_command_expanded().unwrap(),
            "nc -X 5 -x proxy:1080 web.example 2222 # deploy 100% %n %"
        );
        assert_eq!(HostTarget::default().proxy_command_expanded(), None);
    }
}
