//! Pembaca `~/.ssh/config` sederhana, hanya dipakai saat impor (`I`); shelm
//! tidak membacanya otomatis. Didukung: Host, HostName, User, Port,
//! IdentityFile, ProxyJump. Pola wildcard dipakai sebagai default.

use std::path::Path;

use crate::Host;

/// Entri host konkret dari ssh config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshConfigHost {
    pub alias: String,
    pub host: Host,
    /// ProxyJump belum didukung shelm; ditampilkan sebagai peringatan.
    pub proxy_jump: Option<String>,
}

#[derive(Default, Clone)]
struct Block {
    patterns: Vec<String>,
    hostname: Option<String>,
    user: Option<String>,
    port: Option<u16>,
    identity: Option<String>,
    proxy_jump: Option<String>,
}

/// Layanan Git hosting yang dikenal. Entri ke sini bukan server untuk shell.
const GIT_FORGES: &[&str] = &[
    "github.com",
    "gitlab.com",
    "bitbucket.org",
    "ssh.dev.azure.com",
    "vs-ssh.visualstudio.com",
    "codeberg.org",
    "gitea.com",
    "sr.ht",
    "git.sr.ht",
    "source.developers.google.com",
];

impl SshConfigHost {
    /// `true` untuk remote Git (GitHub, GitLab, Bitbucket, dll. atau user `git`),
    /// yang tidak menyediakan shell sehingga tidak relevan untuk manajemen server.
    pub fn is_git_remote(&self) -> bool {
        let addr = self.host.address.to_ascii_lowercase();
        let forge = GIT_FORGES
            .iter()
            .any(|f| addr == *f || addr.ends_with(&format!(".{f}")));
        forge || self.host.user.as_deref() == Some("git")
    }
}

pub fn load(path: &Path) -> Vec<SshConfigHost> {
    std::fs::read_to_string(path)
        .map(|s| parse(&s))
        .unwrap_or_default()
}

fn glob_match(pattern: &str, text: &str) -> bool {
    fn rec(p: &[u8], t: &[u8]) -> bool {
        match (p.first(), t.first()) {
            (None, None) => true,
            (Some(b'*'), _) => rec(&p[1..], t) || (!t.is_empty() && rec(p, &t[1..])),
            (Some(b'?'), Some(_)) => rec(&p[1..], &t[1..]),
            (Some(a), Some(b)) if a == b => rec(&p[1..], &t[1..]),
            _ => false,
        }
    }
    rec(pattern.as_bytes(), text.as_bytes())
}

pub fn parse(src: &str) -> Vec<SshConfigHost> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut in_match = false;
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = match line.split_once(|c: char| c.is_whitespace() || c == '=') {
            Some((k, v)) => (
                k.to_ascii_lowercase(),
                v.trim_start_matches(['=', ' ', '\t']).trim(),
            ),
            None => continue,
        };
        let value = value.trim_matches('"');
        match key.as_str() {
            "host" => {
                in_match = false;
                blocks.push(Block {
                    patterns: value.split_whitespace().map(str::to_string).collect(),
                    ..Default::default()
                });
            }
            // Blok Match tidak didukung: abaikan isinya.
            "match" => in_match = true,
            _ if in_match => {}
            _ => {
                let Some(b) = blocks.last_mut() else { continue };
                match key.as_str() {
                    "hostname" => b.hostname.get_or_insert_with(|| value.to_string()),
                    "user" => b.user.get_or_insert_with(|| value.to_string()),
                    "identityfile" => b.identity.get_or_insert_with(|| value.to_string()),
                    "proxyjump" => b.proxy_jump.get_or_insert_with(|| value.to_string()),
                    "port" => {
                        if b.port.is_none() {
                            b.port = value.parse().ok();
                        }
                        continue;
                    }
                    _ => continue,
                };
            }
        }
    }

    let mut out = Vec::new();
    for b in &blocks {
        for alias in &b.patterns {
            if alias.contains(['*', '?', '!'])
                || out.iter().any(|h: &SshConfigHost| &h.alias == alias)
            {
                continue;
            }
            // Gabungkan semua blok yang cocok, nilai pertama menang (semantik OpenSSH).
            let mut merged = Block::default();
            for other in blocks.iter().filter(|o| {
                o.patterns
                    .iter()
                    .any(|p| !p.starts_with('!') && glob_match(p, alias))
            }) {
                merged.hostname = merged.hostname.or_else(|| other.hostname.clone());
                merged.user = merged.user.or_else(|| other.user.clone());
                merged.port = merged.port.or(other.port);
                merged.identity = merged.identity.or_else(|| other.identity.clone());
                merged.proxy_jump = merged.proxy_jump.or_else(|| other.proxy_jump.clone());
            }
            let address = merged
                .hostname
                .map(|h| h.replace("%h", alias))
                .unwrap_or_else(|| alias.clone());
            out.push(SshConfigHost {
                alias: alias.clone(),
                host: Host {
                    name: alias.clone(),
                    address,
                    port: merged.port,
                    user: merged.user,
                    key: merged.identity,
                    ..Default::default()
                },
                proxy_jump: merged.proxy_jump.filter(|p| p != "none"),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hosts_and_wildcard_defaults() {
        let cfg = r#"
# komentar
Host web web-alias
    HostName 10.0.0.5
    User deploy
    Port=2222
    IdentityFile ~/.ssh/web

Host db
  HostName db.internal
  ProxyJump bastion

Match host foo
  User ignored

Host *
  User root
  IdentityFile ~/.ssh/default
"#;
        let hosts = parse(cfg);
        let names: Vec<_> = hosts.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(names, ["web", "web-alias", "db"]);
        let web = &hosts[0].host;
        assert_eq!(
            (web.address.as_str(), web.port, web.user.as_deref()),
            ("10.0.0.5", Some(2222), Some("deploy"))
        );
        assert_eq!(web.key.as_deref(), Some("~/.ssh/web"));
        let db = &hosts[2];
        assert_eq!(db.host.user.as_deref(), Some("root"));
        assert_eq!(db.host.key.as_deref(), Some("~/.ssh/default"));
        assert_eq!(db.proxy_jump.as_deref(), Some("bastion"));
    }

    #[test]
    fn detects_git_remotes() {
        let hosts = parse(
            "Host github-work\n  HostName github.com\n  User git\n\
             Host gl\n  HostName altssh.gitlab.com\n\
             Host selfhosted\n  HostName git.example.com\n  User git\n\
             Host vps\n  HostName 203.0.113.5\n  User root\n",
        );
        let flags: Vec<_> = hosts
            .iter()
            .map(|h| (h.alias.as_str(), h.is_git_remote()))
            .collect();
        assert_eq!(
            flags,
            [
                ("github-work", true),
                ("gl", true),
                ("selfhosted", true),
                ("vps", false)
            ]
        );
    }

    #[test]
    fn glob() {
        assert!(glob_match("*.example.com", "a.example.com"));
        assert!(glob_match("web?", "web1"));
        assert!(!glob_match("web?", "web12"));
    }
}
